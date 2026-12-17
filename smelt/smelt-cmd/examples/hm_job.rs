//! hm_job BASE: the hm pair's draw built from our own parts (draws::layout_prog with our programs' DMA lists, pds.rs
//! vertex fetch program, frag_block for the shared DMAs) and compared word for word with the HM1 capture (BASE =
//! mkk03 base, vendor data in the scratchpad). Prints every word that differs and where layout_prog put it.
use smelt_cmd::draws::{
    frag_block, layout_prog_opt, Dma, DrawExt, DrawIn, DrawOpts, DrawProg, FragDma, Pipe, Programs,
    Src, PDS,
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
    let sh = DmaProgram {
        preload: 0,
        write: None,
        fetch: None,
        dmas: vec![(ubo, 3, 16), (rec, 0, 3)],
        usc: None,
    };
    let (shcode, shdata) = sh.assemble();
    cmp("shared PDS code (pds.rs)", PDS + 0x1db00, &shcode);
    cmp("shared PDS data (pds.rs)", PDS + vs[4] as u64, &shdata);
    // layout_prog_opt with these operands (02d11ec): our vertex data and size word, no literals, no fragment block,
    // shared block without DOUTU
    let st = 0x80_0037_6100u64;
    let consts = st - 0x100;
    let mut p = Programs::vendor32();
    p.consts = consts;
    p.pds_data = PDS + 0x1f000;
    let r = 6u32; // highest fetched register + 1 (vertex.rs vdm_w23_inputs = 3)
    let size = 8 + 8 * 1 + 4 * (2 - 1);
    let opt = DrawOpts {
        vs_data: Some((vdata.clone(), size, r.div_ceil(2))),
        no_literals: true,
        no_frag_block: true,
        shared_no_doutu: true,
        ..Default::default()
    };
    let pipe = Pipe {
        sh_code: 0x1db0,
        vs_code: 0x1000_1da8,
        usc_vs: 0xe0_0024_9480,
        usc_sh: 0,
        usc_frag: 0,
        ed: 0xd1,
        blend: false,
        fetch: false,
        literals: [0; 4],
    };
    // push and colour blocks: our pair reads no push constants; the capture's (captri's unused push data) are kept
    let draw = DrawIn {
        push: rd(consts, 7).unwrap().try_into().unwrap(),
        colour: rd(consts + 0x20, 4).unwrap().try_into().unwrap(),
        count: 3,
        first: 0,
        index: None,
        scissor: None,
        viewport: None,
        vertex_offset: 0,
    };
    let ext = DrawExt {
        pipe: 0,
        bindings: vec![],
        new_push: true,
    };
    let prog = DrawProg {
        lits: vec![],
        frag: vec![],
        frag_doutu: false,
        shared: Some(shared),
        vs_outputs: 8,
    };
    let o = layout_prog_opt(&[draw], &[ext], &[pipe], &p, &[Some(prog)], &[opt]);
    cmp("VDM stream (layout_prog_opt)", STREAM, &o.stream);
    println!(
        "state0 {:x?} render {:#x} bg {:#x} eot {:#x} term {:#x} state_record {:08x?}",
        o.state0, o.render_off, o.bg_off, o.eot_off, o.term, o.state_record
    );
    for (va, w) in &o.objects {
        cmp("object (layout_prog_opt)", *va, w);
    }
    Ok(())
}
