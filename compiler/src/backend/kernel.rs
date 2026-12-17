//! Kernel (integer) scheduling and register allocation over t and R1-R8.
//!
//! Limits as captured: sources t and R1-R8 (fields of 3 or 4 bits; sub/add/mul first source t, R1-R7);
//! destinations t, R1-R8 (R9-R11 hold the shell's addresses, R12-R15 cannot be read back by any proven source field).
//! shl/and write t only. No spilling (spill code is unknown): a program that needs more registers is refused.
//! Hazards: a group never reads a register written by the group right before it (ALUOWN: one spacer group was
//! enough with bit 45, which every arithmetic group gets); list scheduling fills the gap with independent groups and
//! inserts a spacer `sub` into a free register otherwise.

use super::catalogue::{catalogue, Dst, Kind, Op as GOp, Stage};
use super::{emit, refuse, Group, Program};
use crate::ir::{BinOp, Func, Op, Scalar, V};
use crate::Error;
use std::collections::BTreeMap;

/// Registers in the order they are tried: those our own runs wrote first.
const PREF: [u8; 9] = [0, 5, 6, 7, 8, 1, 2, 3, 4];
const END: i64 = i64::MAX;

fn konst(f: &Func, v: V) -> Option<u32> {
    match &f.insts[v as usize].op {
        Op::Const(c) => c[0],
        _ => None,
    }
}

pub fn compile(f: &Func, outputs: &[(u32, u8)]) -> Result<Program, Error> {
    let mut input: BTreeMap<V, u8> = BTreeMap::new();
    let mut store: BTreeMap<V, u8> = BTreeMap::new();
    for (v, i) in f.insts.iter().enumerate() {
        let v = v as V;
        match &i.op {
            Op::LoadBuf { binding: 0, offset } if i.ty.s == Scalar::I32 => {
                let o = konst(f, *offset).ok_or_else(|| {
                    refuse("load at a computed offset: the shell loads byte 4k into R(k+1)")
                })?;
                if o % 4 != 0 || o / 4 >= 8 {
                    return Err(refuse(format!(
                        "load at byte {o}: the shell loads bytes 0-28 only"
                    )));
                }
                input.insert(v, (o / 4 + 1) as u8);
            }
            Op::StoreBuf {
                binding: 0,
                offset,
                val,
            } => {
                let o = konst(f, *offset).ok_or_else(|| refuse("store at a computed offset"))?;
                let r = outputs
                    .iter()
                    .find(|x| x.0 == o)
                    .ok_or_else(|| {
                        refuse(format!(
                            "store at byte {o}: no output register in the target"
                        ))
                    })?
                    .1;
                if store.insert(*val, r).is_some_and(|x| x != r) {
                    return Err(refuse(
                        "one value stored to two output registers: no proven move",
                    ));
                }
            }
            Op::Const(_) | Op::Bin(..) => {}
            other => return Err(refuse(format!("{other:?} in a kernel: no proven group"))),
        }
    }
    let mut outs: Vec<u8> = store.values().copied().collect();
    outs.sort();
    if outs.windows(2).any(|w| w[0] == w[1]) {
        return Err(refuse("two values stored from the same register"));
    }
    for (v, r) in &store {
        if let Some(&ir) = input.get(v) {
            if ir != *r {
                return Err(refuse(format!(
                    "loaded word stored from another register (R{ir} -> {r}): no proven move group"
                )));
            }
        }
    }
    // the groups: values reachable from the stores
    let mut need = vec![false; f.insts.len()];
    let mut stack: Vec<V> = store.keys().copied().collect();
    while let Some(v) = stack.pop() {
        if need[v as usize] || input.contains_key(&v) {
            continue;
        }
        need[v as usize] = true;
        match &f.insts[v as usize].op {
            Op::Bin(_, a, b) => stack.extend([*a, *b]),
            Op::Const(_) => {
                return Err(refuse(
                    "integer constant operand: no proven literal form for integer groups",
                ))
            }
            other => return Err(refuse(format!("{other:?}: no proven group"))),
        }
    }
    let gop = |v: V| -> Result<(GOp, V, V), Error> {
        let Op::Bin(o, a, b) = f.insts[v as usize].op else {
            unreachable!()
        };
        Ok((
            match o {
                BinOp::Add => GOp::IAdd,
                BinOp::Sub => GOp::ISub,
                BinOp::Mul => GOp::IMul,
                BinOp::Shl => GOp::IShl,
                BinOp::And => GOp::IAnd,
                o => return Err(refuse(format!("integer {o:?}: no proven group"))),
            },
            a,
            b,
        ))
    };
    let ops: Vec<V> = (0..f.insts.len() as V)
        .filter(|v| need[*v as usize])
        .collect();
    for &v in &ops {
        let (o, a, b) = gop(v)?;
        if matches!(o, GOp::IShl | GOp::IAnd) && !(input.contains_key(&a) && input.contains_key(&b))
        {
            return Err(refuse(
                "shl/and of a computed value: shl/and ran only on loaded words, without bit 45",
            ));
        }
    }
    // list scheduling: avoid reading the previous group's result
    let mut order: Vec<V> = vec![];
    let mut done: Vec<V> = vec![];
    while order.len() < ops.len() {
        let ready: Vec<V> = ops
            .iter()
            .copied()
            .filter(|v| !done.contains(v))
            .filter(|&v| {
                let (_, a, b) = gop(v).unwrap();
                [a, b]
                    .iter()
                    .all(|x| input.contains_key(x) || done.contains(x))
            })
            .collect();
        let prev = order.last().copied();
        let v = ready
            .iter()
            .copied()
            .find(|&v| {
                let (_, a, b) = gop(v).unwrap();
                Some(a) != prev && Some(b) != prev
            })
            .unwrap_or(ready[0]);
        order.push(v);
        done.push(v);
    }
    // live intervals [def, last use] in schedule positions; inputs defined at -1; stored values live to the end
    let pos: BTreeMap<V, i64> = order
        .iter()
        .enumerate()
        .map(|(i, v)| (*v, i as i64))
        .collect();
    let mut iv: BTreeMap<V, (i64, i64)> = BTreeMap::new();
    for (&v, _) in &input {
        iv.insert(v, (-1, -1));
    }
    for &v in &order {
        iv.insert(v, (pos[&v], pos[&v]));
    }
    for &v in &order {
        let (_, a, b) = gop(v)?;
        for x in [a, b] {
            let e = iv.get_mut(&x).unwrap();
            e.1 = e.1.max(pos[&v]);
        }
    }
    for v in store.keys() {
        iv.get_mut(v).unwrap().1 = END;
    }
    // allocation: inputs and stored values are precoloured, shl/and results go to t
    let mut reg: BTreeMap<V, u8> = BTreeMap::new();
    let overlap = |x: (i64, i64), y: (i64, i64)| !(x.1 < y.0 || y.1 < x.0);
    let mut take = |reg: &mut BTreeMap<V, u8>, v: V, r: u8| -> bool {
        let busy = reg.iter().any(|(w, &rr)| rr == r && overlap(iv[w], iv[&v]));
        if !busy {
            reg.insert(v, r);
        }
        !busy
    };
    for (&v, &r) in &input {
        if iv[&v].1 >= 0 || store.contains_key(&v) {
            take(&mut reg, v, r);
        }
    }
    for (&v, &r) in &store {
        if !input.contains_key(&v) && !take(&mut reg, v, r) {
            return Err(refuse(format!(
                "output register {r} is busy while v{v} must stay in it"
            )));
        }
    }
    for &v in &order {
        if reg.contains_key(&v) {
            if matches!(gop(v)?.0, GOp::IShl | GOp::IAnd) && reg[&v] != 0 {
                return Err(refuse(
                    "shl/and result stored from a register other than t: shl/and write t only",
                ));
            }
            continue;
        }
        let tries: &[u8] = if matches!(gop(v)?.0, GOp::IShl | GOp::IAnd) {
            &[0]
        } else {
            &PREF
        };
        if !tries.iter().any(|&r| take(&mut reg, v, r)) {
            return Err(refuse(format!(
                "v{v}: out of registers (t, R1-R8 all live; no spill code is known)"
            )));
        }
    }
    // emit with spacers
    let cat = catalogue();
    let form_for = |o: GOp, d: u8, a: u8, b: u8| {
        let mut rows: Vec<_> = cat
            .iter()
            .filter(|f| f.stage == Stage::Kernel && f.op == o)
            .filter(|f| matches!(f.dst, Dst::Reg(m) if (m >> d) & 1 == 1))
            .filter(|f| {
                f.slots[0].is_some_and(|s| (s.regs >> a) & 1 == 1)
                    && f.slots[1].is_some_and(|s| (s.regs >> b) & 1 == 1)
            })
            .collect();
        rows.sort_by_key(|f| std::cmp::Reverse(f.proof));
        rows.first().copied()
    };
    let mut p = Program::default();
    let mut last_dst: Option<u8> = None;
    for (i, &v) in order.iter().enumerate() {
        let (o, a, b) = gop(v)?;
        let (mut ra, mut rb, d) = (reg[&a], reg[&b], reg[&v]);
        let mut form = form_for(o, d, ra, rb);
        if form.is_none() && matches!(o, GOp::IAdd | GOp::IMul | GOp::IAnd) {
            std::mem::swap(&mut ra, &mut rb);
            form = form_for(o, d, ra, rb);
            if form.is_some() {
                p.notes.push(format!(
                    "v{v}: operands swapped so the first source fits its 3-bit field (exact)"
                ));
            }
        }
        let form = form.ok_or_else(|| refuse(format!("v{v}: {o:?} r{d} = r{ra}, r{rb}: no proven form (first source field holds t, R1-R7)")))?;
        if last_dst.is_some_and(|w| w == ra || w == rb) {
            // a spacer: sub into a register free at this point, reading registers the previous group did not write
            let free = |r: u8| {
                !reg.iter()
                    .any(|(w, &rr)| rr == r && iv[w].0 <= i as i64 - 1 && iv[w].1 >= i as i64)
            };
            let sd = PREF
                .iter()
                .copied()
                .find(|&r| free(r) && Some(r) != last_dst)
                .ok_or_else(|| refuse("no free register for a spacer group"))?;
            let ss = (1..=7u8).find(|&r| Some(r) != last_dst && r != sd).unwrap();
            let sf = form_for(GOp::ISub, sd, ss, ss).unwrap();
            p.groups.push(emit(sf, [Some(ss), Some(ss), None], sd)?);
            p.notes.push(format!(
                "spacer sub r{sd} before v{v}: it reads r{} written by the group before",
                last_dst.unwrap()
            ));
        }
        p.groups.push(emit(form, [Some(ra), Some(rb), None], d)?);
        last_dst = Some(d);
    }
    let _ = Kind::Temp;
    Ok(p)
}

/// Spacer groups in a program (for counting).
pub fn spacers(p: &Program) -> usize {
    p.notes.iter().filter(|n| n.starts_with("spacer")).count()
}

/// Kernel registers after a program: for the interpreter.
pub fn regs_of(g: &Group) -> (u8, [Option<u8>; 3]) {
    (g.dst, g.regs)
}
