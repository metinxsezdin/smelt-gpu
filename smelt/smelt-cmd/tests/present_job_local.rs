//! Local check of present_job (present.rs), run only when PRESENT_REF names a replay input that passed on the phone
//! (tri.cmd, tri_va.bin) with PRESENT_BASE (the capture base, vendor programs), PRESENT_PAGE0 (tri_va.bin with the
//! driver page-0 buffers), PRESENT_W/H and PRESENT_OUT (where the assembled input is written for reachdiff.py).
//! Vendor data stays in those local files, never in git.
use smelt_cmd::assemble::{by_buffer, diff, write_tri, Alloc, Page0};
use smelt_cmd::present::{present_job, PresentJob, Vendor};
use smelt_cmd::snap::Snapshot;
use smelt_cmd::{Block, Desc, Draw, Format, Placed, Target, Tiling};
use std::path::Path;

#[test]
fn present_job_local() {
    let Ok(rf) = std::env::var("PRESENT_REF") else {
        eprintln!("PRESENT_REF not set: skipped");
        return;
    };
    let ev = |k: &str| std::env::var(k).unwrap();
    let (w, h): (u32, u32) = (ev("PRESENT_W").parse().unwrap(), ev("PRESENT_H").parse().unwrap());
    let r = Snapshot::load_tri(Path::new(&rf)).unwrap();
    let rd = |a: u64, n: usize| r.find(a, n).map(|(i, at)| r.bufs[i].words[at..at + n].to_vec()).unwrap();
    // The allocator's list: the replay's buffers and its hidden (GPU-only) ones from ptrcheck_args.txt.
    let mut alloc = Alloc { bufs: r.bufs.iter().map(|b| (b.va, 4 * b.words.len() as u64, b.flags)).collect() };
    let args = std::fs::read_to_string(Path::new(&rf).join("ptrcheck_args.txt")).unwrap();
    for a in args.split_whitespace().filter(|a| a.contains(':')) {
        let (va, n) = a.split_once(':').unwrap();
        alloc.bufs.push((u64::from_str_radix(va, 16).unwrap(), u64::from_str_radix(n, 16).unwrap(), 0x333));
    }
    // The PM meta table page: the render sets it up itself in the replay (not in its dump).
    alloc.bufs.push((smelt_cmd::fixed::PM_META, 0x1000, 0x333));
    alloc.bufs.sort();
    let page0 = Page0::load(Path::new(&ev("PRESENT_PAGE0"))).unwrap();
    let mut d = Desc::new(Target { width: w, height: h, tiling: Tiling::Linear, format: Format::Rgba8 });
    d.draws = vec![Draw::triangles(1, Draw::BASE_CORNERS, 0)];
    let st0 = rd(0xeb_0000_2000, 40);
    let mut v = Vendor { st0: st0.clone(), ed: 0, sh_usc: rd(smelt_cmd::draws::PDS + st0[4] as u64, 8)[6], vs: vec![] };
    v.ed = rd(v.state(), 23)[5];
    // The capture's layout: constants where its stream's state names them; what desc.rs places after them moves too.
    let delta = v.consts() - d.layout.consts;
    let l = &mut d.layout;
    l.consts += delta;
    l.tdm_stream += delta;
    if l.ta_ctrl == l.ta_buf { l.ta_ctrl += delta; }
    let ta10 = (r.parts["TA"][4] as u64) | (r.parts["TA"][5] as u64) << 32;
    if l.ta_buf_size != 0 { l.extra = ta10 + l.ta_buf_size; l.ta_buf = ta10; } else { l.ta_buf += delta; l.extra += delta; }
    eprintln!("delta {delta:#x} TA+0x10 {ta10:#x} layout {:#x?}", l);
    v.vs = rd(smelt_cmd::draws::PDS + st0[24] as u64, ((st0[23] >> 1) & 0x1ff) as usize * 4);
    let blk = |name: &'static str, va: u64, words: Vec<u32>| Placed { va, block: Block { name, src: vec![None; words.len()], words } };
    // Vendor parts, from the capture base (local file): the gl_VertexIndex vertex program, the fragment PDS code word
    // and the 0xed entry's 6-word DOUTI block (4 words of W/UV iterator descriptors + 2 DOUTI PDS words).
    let base = Snapshot::load_va(&Path::new(&ev("PRESENT_BASE")).join("tri_va.bin")).unwrap();
    let bw = |a: u64, n: usize| base.find(a, n).map(|(i, at)| base.bufs[i].words[at..at + n].to_vec()).unwrap();
    let vendor_blocks = vec![
        blk("vendor vertex USC program, gl_VertexIndex form (capture)", 0xe0_0024_9480, bw(0xe0_0024_9480, 0xe8 / 4)),
        blk("vendor fragment PDS code word (capture)", 0xda_0001_dc00, bw(0xda_0001_dc00, 1)),
        blk("vendor 0xed DOUTI block (capture)", 0xda_0001_dc80, bw(0xda_0001_dc80, 6)),
        blk("vendor 0xed entry 0xd1 words 2-3, DOUTI block (capture)", 0xed_0000_0d18, bw(0xed_0000_0d18, 2)),
        blk("vendor sampler entry words 4-5 (capture)", 0xf0_4000_fff0, bw(0xf0_4000_fff0, 2)),
    ];
    // Ours: texture (phone_present's test picture), its image and sampler entries (texstate), the fragment program
    // (platform pvrtex::program, taken from the replay input: smelt-cmd cannot call platform).
    let (tva, tsize) = (0x80_4000_0000u64, ((w as u64 * h as u64 * 4) + 0xfff) & !0xfff);
    let (image_entry, sampler_entry) = (0xf0_0001_0020u64, 0xf0_4000_ffe0u64);
    let smp = smelt_cmd::texstate::sampler(&smelt_cmd::texstate::Sampler { aniso: 1, border: 4, u: 2, v: 2, w: 2, ..Default::default() }).unwrap();
    let img = smelt_cmd::texstate::guest_linear_image(tva, tsize, 0, w, h, smelt_cmd::texstate::Format::Rgba8, "rgba", w * 4, 1).unwrap();
    let own = vec![
        blk("texture picture (phone_present test data)", tva, rd(tva, tsize as usize / 4)),
        blk("image entry (texstate::guest_linear_image)", image_entry, img.to_vec()),
        blk("sampler entry (texstate::sampler nearest clamp)", sampler_entry, smp.to_vec()),
        blk("fragment program (pvrtex::program, from the replay input)", 0xe0_0024_9600, rd(0xe0_0024_9600, 7)),
    ];
    let spm_size = args.split_whitespace().skip_while(|a| *a != "--spm-alloc").nth(1).map(|a| u64::from_str_radix(a.split_once(':').unwrap().1, 16).unwrap()).unwrap();
    d.layout.spm = d.layout.image + d.layout.image_size + 0x1000;
    d.layout.state_record = 0x80_0002_0e00;
    let j = PresentJob { desc: d, vendor: v, vendor_blocks, own, sync: 0, spm_size, image_entry, sampler_entry, fetch: None };
    let s = present_job(&j, &alloc, &page0).unwrap();
    // The vertex-buffer form (PRESENT_VS_JSON: compiler own_vertex_tex output), written to PRESENT_FETCH_OUT; checked
    // with reachdiff.py against the gl_VertexIndex form (differences only in the vertex program, its PDS, the stream).
    if let (Ok(js), Ok(fo)) = (std::env::var("PRESENT_VS_JSON"), std::env::var("PRESENT_FETCH_OUT")) {
        let t = std::fs::read_to_string(js).unwrap();
        let a = t.find("\"vs\":[").unwrap() + 6;
        let usc: Vec<u32> = t[a..a + t[a..].find(']').unwrap()].split(',').map(|x| x.trim().parse().unwrap()).collect();
        // PRESENT_VB: the vertex buffer page (default 0x8041000000, the first vb run; 0x8000373000 = an allocated
        // ordinary page, as hm_asm2).
        let vb = std::env::var("PRESENT_VB").map(|v| u64::from_str_radix(v.trim_start_matches("0x"), 16).unwrap()).unwrap_or(0x80_4100_0000);
        let f = |x: f32| x.to_bits();
        let vert = |x: f32, y: f32, u: f32, v: f32| [f(x), f(y), 0, f(1.0), f(u), f(v), 0, 0];
        let vertices = vec![vert(-1.0, -1.0, 0.0, 0.0), vert(3.0, -1.0, 2.0, 0.0), vert(-1.0, 3.0, 0.0, 2.0)];
        let mut j2 = PresentJob { desc: j.desc.clone(), vendor: Vendor { st0: j.vendor.st0.clone(), ed: j.vendor.ed, sh_usc: j.vendor.sh_usc, vs: j.vendor.vs.clone() },
            vendor_blocks: j.vendor_blocks.iter().filter(|b| !b.block.name.starts_with("vendor vertex USC")).cloned().collect(),
            own: j.own.clone(), sync: 0, spm_size, image_entry, sampler_entry,
            fetch: Some(smelt_cmd::present::Fetch { usc, vb, stride: 24, vertices }) };
        let mut alloc2 = alloc.clone();
        if !alloc2.bufs.iter().any(|b| vb >= b.0 && vb < b.0 + b.1) {
            alloc2.bufs.push((vb, 0x1000, 0x333));
        }
        assert!(present_job(&j2, &alloc2, &page0).unwrap_err().contains("only 32 is measured"));
        j2.fetch.as_mut().unwrap().stride = 32;
        let s2 = present_job(&j2, &alloc2, &page0).unwrap();
        write_tri(&s2, Path::new(&fo)).unwrap();
        // VDM size word for 6 registers (nb 3) and a 20-word fetch block, as HM1 (0x00c0000a); stream w4 moves to the
        // shared data after the larger vertex block; the vertex buffer is in place.
        let st = |s: &Snapshot, k: usize| s.find(0xeb_0000_2000 + 4 * k as u64, 1).map(|(i, at)| s.bufs[i].words[at]).unwrap();
        assert_eq!(st(&s2, 23), 0x00c0_000a);
        assert_eq!((st(&s, 4), st(&s2, 4)), (0x1f030, 0x1f060));
        assert_eq!(s2.find(vb, 24).map(|(i, at)| s2.bufs[i].words[at..at + 24].to_vec()).unwrap(), j2.fetch.as_ref().unwrap().vertices.concat());
    }
    write_tri(&s, Path::new(&ev("PRESENT_OUT"))).unwrap();
    // Differences to the replay input by buffer: all unreached by gfxreach (reachdiff.py: 0 reached words differ at
    // both sizes, the texture and its image entry included). TA +0xa0 is the sync prim (run time).
    let dd = diff(&s, &r);
    let got: Vec<(String, usize)> = by_buffer(&r, &dd).into_iter().map(|(k, n, _)| (k, n)).collect();
    let mut want: Vec<(String, usize)> = vec![("TA".into(), 1), ("0x8000020000".into(), 109), ("0x8000363000".into(), 10)];
    if w == 32 {
        want.extend([("0x8000372000".into(), 6), ("0x8000373000".into(), 1024)]);
    } else {
        want.push(("0x800109e000".into(), 6));
    }
    for (k, n) in [("0xda00010000", 165), ("0xda00019000", 127), ("0xda0001a000", 847), ("0xda0001e000", 232), ("0xda0001f000", 3),
        ("0xe000210000", 770), ("0xe00023a000", 681), ("0xe00023b000", 7063), ("0xe000246000", 2347), ("0xed00000000", 626),
        ("0xf000010000", 3)] {
        want.push((k.into(), n));
    }
    assert_eq!(got, want);
}
