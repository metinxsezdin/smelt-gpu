//! The HM1-shaped job (one draw of a compiled vertex + varying per-pixel pair, linear 32x32 RGBA8, one uniform
//! buffer, one vertex binding) from our own parts, through assemble.rs. Caller: examples/hm_assemble.rs; local check:
//! tests/hm_assemble_local.rs. Addresses are the allocator's (rawtex layout of HM1).
use crate::assemble::{self, Alloc, Page0};
use crate::draws::{
    layout_prog_opt, Dma, DrawExt, DrawIn, DrawOpts, DrawProg, Pipe, Programs, Src, PDS,
};
use crate::pds::{self, Attr, DmaProgram, VS_PRELOAD};
use crate::snap::Snapshot;
use crate::{Block, Desc, Format, Placed, Target, Tiling};

/// Our inputs: compiled programs (compiler own_pair_hm), our data, and the firmware sync address (run time).
pub struct PairJob {
    pub vs: Vec<u32>,
    pub pix: Vec<u32>,
    pub doutu_hi: u32,
    pub douti: Vec<u32>,
    pub ie: [u32; 4],
    /// 16 words, columns.
    pub matrix: Vec<u32>,
    /// 3 vertices of 8 words: pos float4, q float2 (unread), colour half4.
    pub vertices: Vec<[u32; 8]>,
    pub sync: u32,
}

fn blk(name: &'static str, va: u64, words: Vec<u32>) -> Placed {
    Placed {
        va,
        block: Block {
            name,
            src: vec![None; words.len()],
            words,
        },
    }
}

/// The whole input (no TDM command: rawtex makes no copy).
pub fn pair_job(j: &PairJob, alloc: &Alloc, page0: &Page0) -> Result<Snapshot, String> {
    // allocator addresses (inputs)
    let (ubo, rec, vb, consts, spm) = (
        0x80_0037_0000u64,
        0x80_0002_0c00u64,
        0x80_0037_3000u64,
        0x80_0037_6000u64,
        0x80_0037_2000u64,
    );
    let (usc_vs, usc_pix, stream) = (0xe0_0024_9480u64, 0xe0_0024_9580u64, 0xeb_0000_2000u64);
    // build.rs: commands and memory
    let mut d = Desc::new(Target {
        width: 32,
        height: 32,
        tiling: Tiling::Linear,
        format: Format::Rgba8,
    });
    let delta = consts - d.layout.consts; // everything desc.rs places after the constants moves with them
    d.layout.consts = consts;
    d.layout.ta_buf += delta;
    d.layout.tdm_stream += delta;
    if d.layout.ta_ctrl == d.layout.ta_buf - delta {
        d.layout.ta_ctrl += delta;
    }
    d.layout.spm = spm;
    d.layout.readback = 0x80_0037_4000;
    d.layout.state_record = 0x80_0002_0e00; // allocator: driver record page
    let sync = j.sync;
    let built =
        crate::build(&d, &crate::fixed::geom_ctx_input(), sync).map_err(|e| e.to_string())?;
    let mut blocks = crate::fixed::all_blocks(&d.layout);
    blocks.push(blk(
        "bg USC +0..+0xc (size.rs)",
        crate::fixed::U_SPM,
        crate::size::usc_spm_words(0x1000, spm).to_vec(),
    ));
    // end-of-tile program (passes.rs), one cleared stored RGBA8 target
    use crate::passes::{eot_program_t, AttFormat, Attachment, LoadOp};
    let att = [Attachment {
        format: AttFormat::Rgba8,
        load: LoadOp::Clear,
        store: true,
        memoryless: false,
        clear: [d.clear, 0],
    }];
    blocks.push(blk(
        "eot USC (passes.rs)",
        0xe0_0024_a000,
        eot_program_t(&att, None, true)
            .map_err(|e| e.to_string())?
            .words,
    ));
    // target image pre-fill (our test data: 0xdeadbeef, so unwritten pixels show)
    blocks.push(blk(
        "readback pre-fill",
        d.layout.readback,
        vec![0xdead_beef; 1024],
    ));
    // programs
    blocks.push(blk("vertex USC (compiler)", usc_vs, j.vs.clone()));
    // per-pixel program: descriptor (DOUTU of usc_pix), its DOUTI block, and the 0xed entry pointing at both
    let hi = j.doutu_hi;
    blocks.push(blk(
        "per-pixel descriptor",
        PDS + 0x1db80,
        vec![((usc_pix - 0xe0_0000_0000) >> 2) as u32, hi, 0, 0],
    ));
    blocks.push(blk(
        "per-pixel DOUTI block (varying.rs)",
        PDS + 0x1dc00,
        j.douti.clone(),
    ));
    blocks.push(blk(
        "0xed entry (varying.rs indirect_entry)",
        0xed_0000_0000 + 16 * 0xd1,
        j.ie.to_vec(),
    ));
    blocks.push(blk("per-pixel USC (compiler)", usc_pix, j.pix.clone()));
    // PDS: vertex fetch and shared DMAs (pds.rs)
    let fetch = DmaProgram {
        preload: VS_PRELOAD,
        write: None,
        dmas: vec![],
        usc: Some((usc_vs, 2)),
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
    };
    let (vcode, vdata) = fetch.assemble();
    blocks.push(blk("vertex PDS code (pds.rs)", PDS + 0x1da80, vcode));
    let sh = DmaProgram {
        preload: 0,
        write: None,
        fetch: None,
        dmas: vec![(ubo, 3, 16), (rec, 0, 3)],
        usc: None,
    };
    blocks.push(blk(
        "shared PDS code (pds.rs)",
        PDS + 0x1db00,
        sh.assemble().0,
    ));
    // draw (layout_prog_opt)
    let mut p = Programs::vendor32();
    p.consts = consts;
    p.pds_data = PDS + 0x1f000;
    let opt = DrawOpts {
        vs_data: Some((vdata, 8 + 8 + 4, 3)),
        no_literals: true,
        no_frag_block: true,
        shared_no_doutu: true,
        ..Default::default()
    };
    let pipe = Pipe {
        sh_code: 0x1db0,
        vs_code: 0x1000_1da8,
        usc_vs,
        usc_sh: 0,
        usc_frag: 0,
        ed: 0xd1,
        blend: false,
        fetch: false,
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
    let prog = DrawProg {
        lits: vec![],
        frag: vec![],
        frag_doutu: false,
        vs_outputs: 8,
        shared: Some(vec![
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
        ]),
    };
    let o = layout_prog_opt(
        &[draw],
        &[DrawExt {
            pipe: 0,
            bindings: vec![],
            new_push: true,
        }],
        &[pipe],
        &p,
        &[Some(prog)],
        &[opt],
    );
    blocks.push(blk(
        "VDM stream (layout_prog_opt)",
        stream,
        o.stream.clone(),
    ));
    // draw 0's state: build.rs writes it at consts + 0x110 after rawtri's literal block; without literals it sits
    // at state0 (consts + 0x100), and the old place is cleared
    let cb = &built
        .mem
        .iter()
        .find(|m| m.va == consts)
        .ok_or("constants block")?
        .block
        .words;
    let mut st: Vec<u32> = cb[0x100 / 4..].to_vec();
    st.drain(0..4);
    st.extend([0; 4]);
    // varying draw-state rules (TARGET4-NOTES 14, mkvary): no fragment block, word 5 bit 31, outputs << 24 | 1 << 16,
    // noperspective 4 << 16
    st[4] = 0;
    st[5] |= 1 << 31;
    st[15] = 8 << 24 | 1 << 16;
    st[16] = 4 << 16;
    if o.state0.0 != consts + 0x100 {
        return Err(format!("state0 {:#x}", o.state0.0));
    }
    blocks.push(blk("draw state moved to state0", o.state0.0, st));
    for (va, w) in &o.objects {
        blocks.push(blk("draw object (layout_prog_opt)", *va, w.clone()));
    }
    // state record words 0 and 2 from layout_prog_opt (build.rs wrote rawtri's)
    blocks.push(blk(
        "state record word 0",
        d.layout.state_record,
        vec![o.state_record[0]],
    ));
    blocks.push(blk(
        "state record word 2",
        d.layout.state_record + 8,
        vec![o.state_record[1]],
    ));
    // the 3-word record the shared program DMAs to S0: the uniform buffer's address, and 0x60 (copied from the
    // HM1 capture, meaning open)
    blocks.push(blk(
        "uniform record",
        rec,
        vec![ubo as u32, (ubo >> 32) as u32, 0x60],
    ));
    // data: matrix, vertices (stride 32)
    blocks.push(blk("uniform buffer: matrix", ubo, j.matrix.clone()));
    for (v, w) in j.vertices.iter().enumerate() {
        blocks.push(blk("vertex buffer", vb + 32 * v as u64, w.to_vec()));
    }
    let mut s = assemble::assemble(&built, &blocks, alloc, page0)?;
    s.parts.insert("TDM", vec![0; s.parts["TDM"].len()]);
    Ok(s)
}

fn num(t: &str, k: &str) -> Vec<f64> {
    let i = t
        .find(&format!("\"{k}\""))
        .unwrap_or_else(|| panic!("{k} missing in the JSON"));
    let j = i + t[i..].find(|c| c == '[' || char::is_numeric(c)).unwrap();
    if !t[j..].starts_with('[') {
        let e = j + t[j..].find(|c: char| !c.is_ascii_digit()).unwrap();
        return vec![t[j..e].parse().unwrap()];
    }
    let (mut d, mut e) = (0, j);
    for (n, c) in t[j..].char_indices() {
        if c == '[' {
            d += 1
        }
        if c == ']' {
            d -= 1;
            if d == 0 {
                e = j + n;
                break;
            }
        }
    }
    t[j..e]
        .split(|c: char| c == ',' || c == '[' || c == ']' || c.is_whitespace())
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect()
}

impl PairJob {
    /// HM_JSON (own_pair_hm) and EXPECT_JSON (expect_hm2.py) to the job's inputs.
    pub fn from_json(hm: &str, ex: &str, sync: u32) -> Result<PairJob, String> {
        let u = |k| num(hm, k).iter().map(|&x| x as u32).collect::<Vec<u32>>();
        let f = |x: f64| (x as f32).to_bits();
        let h = |x: f64| {
            let b = (x as f32).to_bits();
            if x == 0.0 {
                0
            } else {
                ((((b >> 23) & 0xff) as i32 - 112) as u32) << 10
                    | (b >> 13 & 0x3ff)
                    | (b >> 16 & 0x8000)
            }
        };
        let (pos, col) = (num(ex, "POS"), num(ex, "COL"));
        let ie = u("ie");
        Ok(PairJob {
            vs: u("vs"),
            pix: u("pix"),
            doutu_hi: u("doutu_hi")[0],
            douti: u("douti"),
            ie: [ie[0], ie[1], ie[2], ie[3]],
            matrix: num(ex, "M").iter().map(|&x| f(x)).collect(),
            vertices: (0..3)
                .map(|v| {
                    [
                        f(pos[4 * v]),
                        f(pos[4 * v + 1]),
                        f(pos[4 * v + 2]),
                        f(pos[4 * v + 3]),
                        f(0.25),
                        f(0.75),
                        h(col[4 * v]) | h(col[4 * v + 1]) << 16,
                        h(col[4 * v + 2]) | h(col[4 * v + 3]) << 16,
                    ]
                })
                .collect(),
            sync,
        })
    }
}
