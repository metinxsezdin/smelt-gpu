//! Linear-scan register allocation over straight-line scalar IR.
//!
//! The register file is a parameter: how many 32-bit registers there are and which of them are
//! reserved (the real USC register classes and sizes are only partly known, see ISA-NOTES.md).
//! There is no spilling: the spill code of the GPU is unknown, so running out is an error.

use crate::ir::Func;
use crate::Error;

#[derive(Clone, Debug)]
pub struct RegFile {
    pub num_regs: u32,
    pub reserved: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Allocation {
    pub num_regs: u32,
    /// Register of each value; `None` for instructions without a result.
    pub reg: Vec<Option<u32>>,
    /// Most registers live at once.
    pub max_live: u32,
}

/// Live interval `[def, last use]` of every value (last use = def when nothing reads it).
pub fn intervals(f: &Func) -> Vec<Option<(usize, usize)>> {
    let mut iv: Vec<Option<(usize, usize)>> = f
        .insts
        .iter()
        .enumerate()
        .map(|(i, x)| x.op.defines().then_some((i, i)))
        .collect();
    for (i, inst) in f.insts.iter().enumerate() {
        for v in inst.op.operands() {
            if let Some((_, end)) = &mut iv[v as usize] {
                *end = (*end).max(i);
            }
        }
    }
    iv
}

pub fn allocate(f: &Func, rf: &RegFile) -> Result<Allocation, Error> {
    if !f.is_scalar() {
        return Err(Error::Invalid("register allocation needs scalar IR".into()));
    }
    let iv = intervals(f);
    // Free registers, lowest number first.
    let mut free: Vec<u32> = (0..rf.num_regs)
        .rev()
        .filter(|r| !rf.reserved.contains(r))
        .collect();
    let mut active: Vec<(usize, u32)> = vec![]; // (end, reg)
    let mut reg = vec![None; f.insts.len()];
    let mut max_live = 0;
    // Straight-line code: intervals start in instruction order, so the scan order is the order.
    for (i, it) in iv.iter().enumerate() {
        let Some((start, end)) = *it else { continue };
        // A register whose value was last read before this instruction is free again. A value
        // last read by this very instruction stays live: the destination never shares a register
        // with a source (the safe choice while the GPU's operand timing is unknown).
        active.retain(|&(e, r)| {
            if e < start {
                free.push(r);
                false
            } else {
                true
            }
        });
        free.sort_unstable_by(|a, b| b.cmp(a));
        let r = free.pop().ok_or_else(|| {
            Error::OutOfRegisters(format!(
                "v{i} needs a register; {} live, file of {} with {} reserved",
                active.len(),
                rf.num_regs,
                rf.reserved.len()
            ))
        })?;
        reg[i] = Some(r);
        active.push((end, r));
        max_live = max_live.max(active.len() as u32);
    }
    Ok(Allocation {
        num_regs: rf.num_regs,
        reg,
        max_live,
    })
}
