//! pass_assemble DIR RUN: a cap19 pass shape (B: BGRA8 load+store, RGBA16F and R32F memoryless dontCare, one draw)
//! through passes::pass_job and assemble.rs, diffed against the capture by buffer. Allocator inputs (the capture's
//! buffer list, constants, TA control page, PDS offsets, usc word, partial-render USC address) and the page-0 buffers
//! come from the capture (vendor data, scratchpad only).
use smelt_cmd::assemble::{assemble, by_buffer, diff, write_tri, Alloc, Page0, PAGE0};
use smelt_cmd::draws::{Dma, DrawExt, DrawIn, DrawProg, Pipe, Programs, Src};
use smelt_cmd::passes::{pass_job, AttFormat, Attachment, LoadOp};
use smelt_cmd::snap::Snapshot;
use smelt_cmd::{Block, Desc, Format, Placed, Target, Tiling};
use std::path::Path;

fn rd(s: &Snapshot, a: u64, n: usize) -> Vec<u32> {
    s.find(a, n)
        .map(|(i, k)| s.bufs[i].words[k..k + n].to_vec())
        .unwrap_or_default()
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
    let at = |format, load, memoryless: bool| Attachment {
        format,
        load,
        store: !memoryless,
        memoryless,
        clear: [0; 2],
    };
    let atts = [
        at(AttFormat::Bgra8, LoadOp::Load, false),
        at(AttFormat::Rgba16f, LoadOp::Clear, true),
        at(AttFormat::R32f, LoadOp::Clear, true),
    ];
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
    let usc_word = rd(&tr, heap + t3[0x1d0 / 4] as u64 + 0x20, 1)
        .first()
        .copied()
        .unwrap_or(0);
    let pr_usc = 0xe0_0000_0000 + 4 * rd(&tr, 0xda_0001_d980, 1)[0] as u64;
    let mut dp = Programs::vendor32();
    dp.consts = d.layout.consts;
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
        bindings: vec![],
        new_push: true,
    };
    let lit = dp.consts + 0x100;
    // the fragment's 8-word literal block (c1/c2 constants): taken from the capture at consts + 0x100 (shader data,
    // no compiler for this shader yet), placed by layout_prog
    let lits = rd(&tr, lit, 8);
    let fd = DrawProg {
        lits: vec![lits],
        frag: vec![
            Dma {
                src: Src::Va(dp.consts + 0x20),
                dst: 1,
                words: 4,
            },
            Dma {
                src: Src::Lit(0),
                dst: 8,
                words: 2,
            },
        ],
        frag_doutu: true,
        shared: None,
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
    // the pass's PDS data blocks (render, bg, eot) sit inside layout_prog's PDS area object: written again after it
    for p in &b.mem {
        if p.va >> 32 == 0xda
            && o.objects
                .iter()
                .any(|(va, w)| p.va >= *va && p.va < va + 4 * w.len() as u64)
        {
            blocks.push(Placed {
                va: p.va,
                block: p.block.clone(),
            });
        }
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
