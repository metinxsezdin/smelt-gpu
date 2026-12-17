//! Writes the objects of `draws::layout_ext` for pvr/tools/mkdraws.py (one implementation of the layout rules).
//! stdin, one item per line (hex words):
//!   P sh_code vs_code usc_vs usc_sh usc_frag ed blend fetch lit0 lit1 lit2 lit3
//!   D pipe push0..push6 colour0..colour3 count first
//! stdout: `S words..` (VDM stream), `O addr words..` per object, `OFF render bg eot`, `TERM addr`, `SR w0 w2`.
use smelt_cmd::draws::{layout_ext, DrawExt, DrawIn, Pipe, Programs, USC};
use std::io::Read;

fn main() {
    let mut t = String::new();
    std::io::stdin().read_to_string(&mut t).unwrap();
    let h = |s: &str| u64::from_str_radix(s.trim_start_matches("0x"), 16).unwrap();
    let (mut pipes, mut draws, mut ext) = (Vec::new(), Vec::new(), Vec::new());
    for l in t.lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        match f.first() {
            Some(&"P") => {
                let v: Vec<u64> = f[1..].iter().map(|x| h(x)).collect();
                pipes.push(Pipe {
                    sh_code: v[0] as u32,
                    vs_code: v[1] as u32,
                    usc_vs: v[2],
                    usc_sh: v[3],
                    usc_frag: v[4],
                    ed: v[5] as u32,
                    blend: v[6] != 0,
                    fetch: v[7] != 0,
                    literals: [v[8] as u32, v[9] as u32, v[10] as u32, v[11] as u32],
                });
            }
            Some(&"D") => {
                let v: Vec<u32> = f[1..].iter().map(|x| h(x) as u32).collect();
                ext.push(DrawExt { pipe: v[0] as usize, bindings: vec![], new_push: true });
                draws.push(DrawIn {
                    push: v[1..8].try_into().unwrap(),
                    colour: v[8..12].try_into().unwrap(),
                    count: v[12],
                    first: v[13],
                    index: None,
                    scissor: None,
                    viewport: None,
                    vertex_offset: 0,
                });
            }
            _ => {}
        }
    }
    assert!(pipes.iter().all(|p| p.usc_vs > USC));
    let o = layout_ext(&draws, &ext, &pipes, &Programs::vendor32());
    let j = |w: &[u32]| w.iter().map(|x| format!("{x:x}")).collect::<Vec<_>>().join(" ");
    println!("S {}", j(&o.stream));
    for (a, w) in &o.objects {
        println!("O {a:x} {}", j(w));
    }
    println!("OFF {:x} {:x} {:x}", o.render_off, o.bg_off, o.eot_off);
    println!("TERM {:x}", o.term);
    println!("SR {:x} {:x}", o.state_record[0], o.state_record[1]);
}
