//! What each vertex function of a list still lacks to be ours: vlist ROWS.tsv, rows `draws, library file, function, constants index:type:hex,.., vertex formats location:format,..`.
//! Counts and kinds of operations only, no shader text.
use smelt_shaderc::ir::{Cmp, Func, Input, Op, Output};
use smelt_shaderc::{passes, vertex, vgen};
use std::collections::{BTreeMap, BTreeSet};

/// Every kind of thing in `f` the generator does not make, not only the first.
fn missing(f: &Func) -> BTreeMap<String, usize> {
    let mut m = BTreeMap::new();
    let op = |v: u32| &f.insts[v as usize].op;
    let constant = |v: u32| matches!(op(v), Op::Const(_));
    for i in &f.insts {
        let what = match &i.op {
            Op::Input { input: Input::Builtin(b), .. } => format!("input {b}"),
            Op::LoadBuf { binding, offset } if !constant(*offset) => format!("load of buffer {binding} at a computed place"),
            Op::LoadHalf { offset, .. } if !constant(*offset) => "load of a half at a computed place".into(),
            Op::Bin(b, x, y) => match format!("{b:?}").as_str() {
                "FMul" | "FAdd" | "FSub" | "FMin" | "FMax" | "FDiv" => { let u = |v: u32| matches!(op(v), Op::LoadBuf { .. } | Op::Const(_)); if u(*x) && u(*y) { "arithmetic on uniforms alone".into() } else { continue } }
                n => format!("{n}"),
            },
            Op::Cast(c, _) => format!("cast {c:?}"),
            Op::Cmp(Cmp::F { unordered: false, .. }, ..) => continue,
            Op::Cmp(..) => "compare of another kind".into(),
            Op::Soft(s, _) => s.refusal().split(':').next().unwrap_or_default().to_string(),
            Op::Input { .. } | Op::Const(_) | Op::LoadBuf { .. } | Op::LoadHalf { .. } | Op::Fma(..) | Op::Select(..) | Op::Output { .. } | Op::FAbs(_) => continue,
            o => format!("{o:?}").split([' ', '(', '{']).next().unwrap_or("?").to_string(),
        };
        *m.entry(what).or_default() += 1;
    }
    m
}

fn main() {
    let rows = std::fs::read_to_string(std::env::args().nth(1).expect("vlist ROWS.tsv")).unwrap();
    for r in rows.lines() {
        let c: Vec<&str> = r.split('\t').collect();
        let consts: Vec<(u32, u32, Vec<u8>)> = c[3].split(',').filter(|x| !x.is_empty()).map(|x| { let p: Vec<&str> = x.split(':').collect(); (p[0].parse().unwrap(), p[1].parse().unwrap(), (0..p[2].len() / 2).map(|i| u8::from_str_radix(&p[2][2 * i..2 * i + 2], 16).unwrap()).collect()) }).collect();
        let formats: Vec<(u32, u32)> = c[4].split(',').filter(|x| !x.is_empty()).map(|x| { let (a, b) = x.split_once(':').unwrap(); (a.parse().unwrap(), b.parse().unwrap()) }).collect();
        let on: Vec<String> = consts.iter().filter(|x| x.2.iter().any(|b| *b != 0)).map(|x| x.0.to_string()).collect();
        print!("{:>6} {} [{}]: ", c[0], c[2], on.join(","));
        let plain = |e: smelt_shaderc::Error| e.to_string().split('`').next().unwrap_or_default().trim_end_matches([':', ' ']).chars().take(230).collect::<String>();
        let Ok(b) = std::fs::read(c[1]) else { println!("no library"); continue };
        // Every refusal of the lowering first: with one, nothing behind it can be said.
        let lowered = smelt_shaderc::lower::specialize_with(&b, c[2], &consts).map(|e| smelt_shaderc::lower::lower_collect(&e));
        match &lowered {
            Ok((_, no)) if !no.is_empty() => { let k: BTreeSet<String> = no.iter().map(|x| x.split('`').next().unwrap_or_default().chars().take(110).collect()).collect(); println!("lowering refuses {}: {k:?}", no.len()); continue }
            Err(e) => { println!("{e}"); continue }
            _ => {}
        }
        let (f, l) = match vertex::air_func(&b, c[2], &consts, &formats, None) { Ok(x) => x, Err(e) => { println!("{}", plain(e)); continue } };
        // VLIST_IR=NAME: that function's operations, for a look on this Mac alone.
        if std::env::var("VLIST_IR").is_ok_and(|n| n.split(',').any(|n| n == c[2])) {
            let h = passes::attributes(&f).map(|a| a.f).unwrap_or(f.clone());
            println!("");
            for (i, x) in h.insts.iter().enumerate() { println!("  {i}: {:?} {:?}", x.ty.s, x.op) }
        }
        let mut keys: Vec<String> = vec![];
        for i in &f.insts { if let Op::Output { output: Output::Varying { key }, .. } = &i.op { if !keys.contains(key) { keys.push(key.clone()) } } }
        let mut say = vec![];
        for (name, live) in [("whole", keys.clone()), ("position alone", vec![])] {
            let g = vertex::drop_dead_varyings(&f, &live);
            let used: BTreeSet<u32> = g.insts.iter().filter_map(|i| match &i.op { Op::Input { input: Input::VertexAttr { location }, .. } => Some(*location), _ => None }).collect();
            let mut m = l.clone();
            m.attr_words.retain(|a| used.contains(&a.0));
            let how = match vertex::select_vertex(&g, &m) {
                Ok(p) if p.doutu_hi.is_some() => "a captured program".to_string(),
                _ => {
                    let passes::Attributes { f: h, least, .. } = passes::attributes(&g).unwrap();
                    match vgen::select(&h, &m) {
                        Ok(p) => format!("group by group: {} words, start {}{}", p.words.len(), p.doutu_hi, if least.is_empty() { "" } else { ", with a floor" }),
                        Err(e) => format!("{}; missing {:?}", plain(e), missing(&h)),
                    }
                }
            };
            say.push(format!("{name}: {how}"));
        }
        println!("{} varyings; {}", keys.len(), say.join(" | "));
    }
}
