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
    // and the 0xed entry's DOUTI code word.
    let base = Snapshot::load_va(&Path::new(&ev("PRESENT_BASE")).join("tri_va.bin")).unwrap();
    let bw = |a: u64, n: usize| base.find(a, n).map(|(i, at)| base.bufs[i].words[at..at + n].to_vec()).unwrap();
    let vendor_blocks = vec![
        blk("vendor vertex USC program, gl_VertexIndex form (capture)", 0xe0_0024_9480, bw(0xe0_0024_9480, 0xe8 / 4)),
        blk("vendor fragment PDS code word (capture)", 0xda_0001_dc00, bw(0xda_0001_dc00, 1)),
        blk("vendor 0xed DOUTI PDS code word (capture)", 0xda_0001_dc80, bw(0xda_0001_dc80, 1)),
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
    let j = PresentJob { desc: d, vendor: v, vendor_blocks, own, sync: 0, spm_size, image_entry, sampler_entry };
    let s = present_job(&j, &alloc, &page0).unwrap();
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
    for (k, n) in [("0xda00010000", 165), ("0xda00019000", 127), ("0xda0001a000", 851), ("0xda0001e000", 232), ("0xda0001f000", 3),
        ("0xe000210000", 770), ("0xe00023a000", 681), ("0xe00023b000", 7063), ("0xe000246000", 2347), ("0xed00000000", 626),
        ("0xf000010000", 3)] {
        want.push((k.into(), n));
    }
    assert_eq!(got, want);
}
