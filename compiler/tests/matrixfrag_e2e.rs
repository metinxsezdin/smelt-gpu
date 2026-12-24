//! iOS's colour matrix programs from the recorded library. Library and live programs stay on this Mac; without them these tests say SKIP.
use smelt_shaderc::{ir::Func, lower, passes};

fn local(p: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("idroid-build/pvr-scratchpad-2026-12-17").join(p)
}

/// The function of a pipeline (`matrix.tsv`: id, function, constants, live words) and its live words.
fn pipeline(id: &str) -> Option<(Func, Vec<u32>)> {
    let t = std::fs::read_to_string(local("hybrid/vert/livefrag/matrix.tsv")).ok()?;
    let b = std::fs::read(local("hybrid/own/air/255d0ba5d72bfedaf4e0e2b4cb80c95c30355cd409dfa9b0ebb7824decb988ad")).ok()?;
    let l: Vec<&str> = t.lines().find(|l| l.starts_with(id)).unwrap_or_else(|| panic!("{id} is not in the list")).split('\t').collect();
    let consts: Vec<(u32, u32, Vec<u8>)> = l[2].split(',').filter(|x| !x.is_empty()).map(|x| {
        let p: Vec<&str> = x.split(':').collect();
        (p[0].parse().unwrap(), p[1].parse().unwrap(), (0..p[2].len() / 2).map(|i| u8::from_str_radix(&p[2][2 * i..2 * i + 2], 16).unwrap()).collect())
    }).collect();
    let f = lower::specialize_with(&b, l[1], &consts).and_then(|e| passes::optimise(&lower::lower(&e)?)).unwrap();
    Some((f, l[3].split(' ').map(|w| u32::from_str_radix(w, 16).unwrap()).collect()))
}

#[test]
fn list() {
    let Ok(ids) = std::env::var("MATRIXFRAG_LIST") else { return };
    for id in ids.split(',') {
        let Some((f, w)) = pipeline(id) else { return println!("SKIP: no library") };
        println!("== {id}, {} live words", w.len());
        for (i, x) in f.insts.iter().enumerate() { println!("  {i}: {:?} {:?}", x.ty.s, x.op) }
    }
}
