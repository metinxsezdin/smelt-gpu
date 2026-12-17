//! hm_job BASE: the hm pair's draw built from our own parts (draws::layout_prog with our programs' DMA lists, pds.rs
//! vertex fetch program, frag_block for the shared DMAs) and compared word for word with the HM1 capture (BASE =
//! mkk03 base, vendor data in the scratchpad). Prints every word that differs and where layout_prog put it.
use smelt_cmd::draws::{
    frag_block, layout_prog, Binding, Dma, DrawExt, DrawIn, DrawProg, FragDma, Pipe, Programs, Src,
    PDS,
};
use smelt_cmd::pds::{self, Attr, DmaProgram, VS_PRELOAD};
use smelt_cmd::snap::Snapshot;
use std::path::Path;

const STREAM: u64 = 0xeb_0000_2000;

fn main() -> Result<(), String> {
    let a: Vec<String> = std::env::args().collect();
    let snap = Snapshot::load_tri(Path::new(&a[1]))?;
    let rd = |va: u64, n: usize| {
        snap.find(va, n)
            .map(|(i, at)| snap.bufs[i].words[at..at + n].to_vec())
    };
    let vs = rd(STREAM, 40).ok_or("stream")?;
    // our parts
    let (ubo, rec, vb) = (0x80_0037_0000u64, 0x80_0002_0c00u64, 0x80_0037_3000u64);
    let shared = vec![
        Dma {
            src: Src::Va(ubo),
            dst: 3,
            words: 16,
        },
        Dma {
            src: Src::Va(rec),
            dst: 0,
            words: 3,
        },
    ];
    let sh_block = frag_block(
        &[
            FragDma {
                src: ubo,
                dst: 3,
                words: 16,
            },
            FragDma {
                src: rec,
                dst: 0,
                words: 3,
            },
        ],
        None,
    );
    let fetch = DmaProgram {
        preload: VS_PRELOAD,
        write: None,
        fetch: Some((
            vec![pds::Binding {
                stride: 32,
                addr: vb,
                size: 0x60,
                inst: false,
            }],
            vec![
                Attr {
                    binding: 0,
                    off: 0,
                    ao: 0,
                    n: 4,
                },
                Attr {
                    binding: 0,
                    off: 24,
                    ao: 4,
                    n: 2,
                },
            ],
        )),
        dmas: vec![],
        usc: Some((0xe0_0024_9480, 2)),
    };
    let (vcode, vdata) = fetch.assemble();
    let cmp = |what: &str, va: u64, ours: &[u32]| {
        let v = rd(va, ours.len()).unwrap_or_default();
        let d: Vec<String> = ours
            .iter()
            .zip(&v)
            .enumerate()
            .filter(|(_, (x, y))| x != y)
            .map(|(i, (x, y))| format!("+{:#x} vendor {y:08x} ours {x:08x}", 4 * i))
            .collect();
        println!(
            "{what} @{va:#x} {} words: {}",
            ours.len(),
            if d.is_empty() {
                "IDENTICAL".into()
            } else {
                d.join(", ")
            }
        );
    };
    cmp("vertex PDS code (pds.rs)", PDS + 0x1da80, &vcode);
    cmp("vertex PDS data (pds.rs)", PDS + vs[24] as u64, &vdata);
    cmp(
        "shared PDS data (frag_block, no DOUTU)",
        PDS + vs[4] as u64,
        &sh_block,
    );
    // layout_prog with these operands
    let mut p = Programs::vendor32();
    p.consts = 0x80_0037_6000;
    p.pds_data = PDS + 0x1f000;
    let pipe = Pipe {
        sh_code: vs[2],
        vs_code: vs[22],
        usc_vs: 0xe0_0024_9480,
        usc_sh: 0xe0_0000_0000,
        usc_frag: 0xe0_0000_0000,
        ed: 0xd1,
        blend: false,
        fetch: true,
        literals: [0; 4],
    };
    let draw = DrawIn {
        push: [0; 7],
        colour: [0; 4],
        count: 3,
        first: 0,
        index: None,
        scissor: None,
        viewport: None,
        vertex_offset: 0,
    };
    let ext = DrawExt {
        pipe: 0,
        bindings: vec![Binding {
            stride: 32,
            va: vb,
            size: 0x60,
        }],
        new_push: false,
    };
    let prog = DrawProg {
        lits: vec![],
        frag: vec![],
        frag_doutu: false,
        shared: Some(shared),
        vs_outputs: 8,
    };
    let o = std::panic::catch_unwind(|| layout_prog(&[draw], &[ext], &[pipe], &p, &[Some(prog)]))
        .map_err(|_| "layout_prog panicked")?;
    let n = o.stream.len().min(40);
    cmp("VDM stream (layout_prog)", STREAM, &o.stream[..n]);
    println!(
        "layout_prog: state0 {:x?} render {:#x} bg {:#x} eot {:#x} term {:#x} state_record {:08x?}",
        o.state0, o.render_off, o.bg_off, o.eot_off, o.term, o.state_record
    );
    for (va, w) in &o.objects {
        cmp(&format!("object (layout_prog)"), *va, &w[..w.len().min(48)]);
    }
    Ok(())
}
