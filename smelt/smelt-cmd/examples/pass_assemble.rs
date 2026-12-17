//! pass_assemble DIR RUN: a cap19 pass shape (B: BGRA8 load+store, RGBA16F and R32F memoryless dontCare, one draw)
//! through passes::pass_job and assemble.rs, diffed against the capture by buffer. Allocator inputs (the capture's
//! buffer list, constants, TA control page, PDS offsets, usc word, partial-render USC address) and the page-0 buffers
//! come from the capture (vendor data, scratchpad only).
use smelt_cmd::assemble::{assemble, by_buffer, diff, write_tri, Alloc, Page0, PAGE0};
use smelt_cmd::draws::{Dma, DrawExt, DrawIn, DrawProg, Pipe, Programs, Src};
use smelt_cmd::fixed::{ED_INDEX, ED_TABLE, P_BG_DESC, P_EOT_CODE, P_EOT_DESC, P_FRAG_CODE, P_PIX_DESC};
use smelt_cmd::passes::{pass_job, AttFormat, Attachment, LoadOp};
use smelt_cmd::pds::{usc_start, DmaProgram};
use smelt_cmd::snap::Snapshot;
use smelt_cmd::{Block, Desc, Format, Kind, Placed, Target, Tiling};
use std::path::Path;

fn rd(s: &Snapshot, a: u64, n: usize) -> Vec<u32> {
    s.find(a, n)
        .map(|(i, k)| s.bufs[i].words[k..k + n].to_vec())
        .unwrap_or_default()
}

fn rd_usc(s: &Snapshot, va: u64) -> Block {
    let mut w = rd(s, va, 128);
    if let Some(e) = w.iter().position(|&x| x == 0x8000_031c) {
        w.truncate(e + 1);
    }
    let mut b = Block::new("caller USC program", 4 * w.len());
    for (i, &x) in w.iter().enumerate() {
        b.set(4 * i, x, Kind::Input, "USC program word from capture");
    }
    b
}

fn main() -> Result<(), String> {
    let a: Vec<String> = std::env::args().collect();
    let tr = Snapshot::load_capture(Path::new(&a[1]), &a[2])?;
    let n: u32 = a[2]
        .rsplit('_')
        .next()
        .and_then(|x| x.parse().ok())
        .ok_or("size from the run name")?;
    let t3 = &tr.parts["3D"];
    let at = |format, load, memoryless: bool, clear| Attachment {
        format,
        load,
        store: !memoryless,
        memoryless,
        clear,
    };
    let mut d = Desc::new(Target {
        width: n,
        height: n,
        tiling: Tiling::Optimal,
        format: Format::Bgra8,
    });
    let heap = d.programs.pds_heap;
    let rdata = rd(&tr, heap + t3[0x54 / 4] as u64, 6);
    let clear = rdata[4] as u64 | (rdata[5] as u64) << 32;
    d.layout.consts = clear - 0x1d0;
    d.layout.ta_ctrl = t3[0x90 / 4] as u64 | (t3[0x94 / 4] as u64) << 32;
    let clr1 = rd(&tr, clear + 4, 2);
    let atts = [
        at(AttFormat::Bgra8, LoadOp::Load, false, [0; 2]),
        at(AttFormat::Rgba16f, LoadOp::Clear, true, [clr1[0], clr1[1]]),
        at(AttFormat::R32f, LoadOp::Clear, true, [0; 2]),
    ];
    let usc_word = rd(&tr, heap + t3[0x1d0 / 4] as u64 + 0x20, 1)
        .first()
        .copied()
        .unwrap_or(0);
    let pr_usc = 0xe0_0000_0000 + 4 * rd(&tr, 0xda_0001_d980, 1)[0] as u64;
    let mut dp = Programs::vendor32();
    dp.consts = d.layout.consts;
    let usc_at = |va: u64| 0xe0_0000_0000 + 4 * rd(&tr, va, 1)[0] as u64;
    dp.usc_vs = usc_at(0xda_0001_f008);
    dp.usc_frag = usc_at(0xda_0001_f038);
    dp.usc_sh = usc_at(0xda_0001_f068);
    let draw = DrawIn {
        push: rd(&tr, dp.consts, 7).try_into().unwrap(),
        colour: rd(&tr, dp.consts + 0x20, 4).try_into().unwrap(),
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
    let lit = dp.consts + 0x100;
    // the fragment and shared literal blocks: taken from the capture at consts + 0x100/+0x110 (shader data,
    // no compiler for this shader yet), placed by layout_prog
    let fd = DrawProg {
        lits: vec![rd(&tr, lit, 4), rd(&tr, lit + 0x10, 4)],
        frag: vec![
            Dma {
                src: Src::Push(0x20),
                dst: 1,
                words: 4,
            },
            Dma {
                src: Src::Lit(0),
                dst: 8,
                words: 3,
            },
        ],
        frag_doutu: true,
        shared: Some(vec![
            Dma {
                src: Src::Push(0),
                dst: 1,
                words: 7,
            },
            Dma {
                src: Src::Lit(1),
                dst: 0xa,
                words: 4,
            },
        ]),
        vs_outputs: 4,
    };
    let sync = tr.parts["TA"][0xa0 / 4];
    let (b, o) = pass_job(
        &d,
        &tr.parts["ctxG"],
        sync,
        &atts,
        &[draw],
        &[ext],
        &[Pipe::of(&dp)],
        &dp,
        usc_word,
        &[Some(fd)],
        Some((pr_usc, 0xda_0001_d980)),
    )
    .map_err(|e| format!("{e:?}"))?;
    let mut blocks: Vec<Placed> = vec![Placed {
        va: 0xeb_0000_2000,
        block: Block {
            name: "VDM stream",
            src: vec![None; o.stream.len()],
            words: o.stream.clone(),
        },
    }];
    for p in smelt_cmd::fixed::all_blocks(&d.layout) {
        if tr.find(p.va, p.block.words.len()).is_some() {
            blocks.push(p); // page-0 blocks are skipped: the capture has no page-0 buffers
        }
    }
    // draw 0's state: build.rs writes it at consts + 0x110; layout_prog says where it goes (state0)
    let cb = &b
        .mem
        .iter()
        .find(|m| m.va == d.layout.consts)
        .ok_or("constants block")?
        .block
        .words;
    let st: Vec<u32> = cb[0x110 / 4..0x110 / 4 + 23].to_vec();
    println!(
        "state0 {:#x} (build.rs +0x110 = {:#x})",
        o.state0.0,
        d.layout.consts + 0x110
    );
    blocks.push(Placed {
        va: o.state0.0,
        block: Block {
            name: "draw state at state0",
            src: vec![None; 23],
            words: st,
        },
    });
    for (va, w) in &o.objects {
        blocks.push(Placed {
            va: *va,
            block: Block {
                name: "draw object",
                src: vec![None; w.len()],
                words: w.clone(),
            },
        });
    }
    blocks.push(Placed {
        va: d.layout.state_record,
        block: Block {
            name: "state record word 0",
            src: vec![None],
            words: vec![o.state_record[0]],
        },
    });
    blocks.push(Placed {
        va: d.layout.state_record + 8,
        block: Block {
            name: "state record word 2",
            src: vec![None],
            words: vec![o.state_record[1]],
        },
    });
    // pass blocks from build_with_pass that overlap fixed::all_blocks or o.objects (render/bg/eot/pr PDS data,
    // clear/load words, P_BG_DESC, P_EOT_CODE, target_state + 0x40): written after them so pass rules win
    let pass_vas = [
        heap + o.render_off as u64,
        heap + o.bg_off as u64,
        heap + o.eot_off as u64,
        0xda_0001_d980,
        heap + P_BG_DESC as u64,
        heap + P_EOT_CODE as u64,
        d.layout.target_state + 0x40,
        clear,
        clear + 0x10,
    ];
    for p in &b.mem {
        if pass_vas.contains(&p.va) {
            blocks.push(Placed {
                va: p.va,
                block: p.block.clone(),
            });
        }
    }
    // caller-input draw/descriptor/USC blocks for this capture
    let (frag_code, _) = DmaProgram {
        dmas: vec![(0, 1, 4), (0, 8, 3)],
        usc: Some((dp.usc_frag, 2)),
        ..Default::default()
    }
    .assemble();
    let mut fc = Block::new("fragment PDS code", 4 * frag_code.len());
    for (i, &w) in frag_code.iter().enumerate() {
        fc.set(4 * i, w, Kind::Measured, "fragment PDS code");
    }
    blocks.push(Placed {
        va: heap + P_FRAG_CODE as u64,
        block: fc,
    });
    let mut ed = Block::new("0xed entry", 12);
    ed.set(0, P_PIX_DESC >> 4, Kind::Measured, "per-pixel USC-start descriptor >> 4");
    ed.set(4, P_FRAG_CODE >> 8, Kind::Measured, "fragment PDS code >> 8");
    ed.set(8, rd(&tr, ED_TABLE + 16 * ED_INDEX as u64 + 8, 1)[0], Kind::Input, "0xed entry word 2");
    blocks.push(Placed {
        va: ED_TABLE + 16 * ED_INDEX as u64,
        block: ed,
    });
    let bg_usc = usc_at(heap + P_BG_DESC as u64);
    let prbg_usc = usc_at(heap + P_EOT_DESC as u64);
    let pix_usc = usc_at(heap + P_PIX_DESC as u64);
    let reload_usc = 0xe0_0000_0000 + 4 * usc_word as u64;
    blocks.push(usc_start(
        "prbg USC start",
        heap + P_EOT_DESC as u64,
        prbg_usc,
        rd(&tr, heap + P_EOT_DESC as u64 + 4, 1)[0],
    ));
    blocks.push(usc_start(
        "per-pixel USC start",
        heap + P_PIX_DESC as u64,
        pix_usc,
        rd(&tr, heap + P_PIX_DESC as u64 + 4, 1)[0],
    ));
    for va in [bg_usc, prbg_usc, reload_usc, pix_usc, dp.usc_vs, dp.usc_sh, dp.usc_frag] {
        blocks.push(Placed {
            va,
            block: rd_usc(&tr, va),
        });
    }
    let alloc = Alloc {
        bufs: tr
            .bufs
            .iter()
            .map(|b| (b.va, 4 * b.words.len() as u64, b.flags))
            .collect(),
    };
    let p0: Vec<_> = PAGE0
        .iter()
        .filter_map(|va| tr.bufs.iter().find(|b| b.va == *va).cloned())
        .collect();
    println!(
        "page-0 buffers in the capture: {} of {} (missing ones: not dumped by the capture)",
        p0.len(),
        PAGE0.len()
    );
    let s = assemble(&b, &blocks, &alloc, &Page0(p0, tr.clone()))?;
    let dd = diff(&s, &tr);
    for (k, n, first) in by_buffer(&tr, &dd) {
        println!("DIFF {k}: {n} words (first {first})");
    }
    println!("TOTAL {} words differ", dd.len());
    if let Some(o) = a.get(3) {
        // OUT/ours and OUT/ref in rawtri form, for pvr/tools/reachdiff.py
        write_tri(&s, &Path::new(o).join("ours"))?;
        write_tri(&tr, &Path::new(o).join("ref"))?;
    }
    Ok(())
}
