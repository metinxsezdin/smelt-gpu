//! Pictures in rows (capture packages capshare1 and capshare2, 2026-12-22, 44 of 44 and 12 of 12 pictures right): targets with rows of their own length, linear
//! RGBA16F and BGRA8 sRGB targets, and sampled pictures in rows. Every address is the layout's, none is taken from a capture.
//! Needs $SMELT_CMD_DATA with sz32/ and capshare1/out (vendor data, never in the repository); skipped otherwise.

use smelt_cmd::passes::*;
use smelt_cmd::snap::Snapshot;
use smelt_cmd::texstate::{sampled_image, sampler, Allocator, Format as Tex, Sampler};
use smelt_cmd::{build, Desc, Format, Layout, Target, Tiling};
use std::path::PathBuf;

fn data() -> Option<PathBuf> {
    let d = std::env::var_os("SMELT_CMD_DATA").map(PathBuf::from).filter(|d| d.join("capshare1/out").is_dir());
    if d.is_none() {
        eprintln!("SKIP: set SMELT_CMD_DATA to the folder with sz32/ and capshare1/out");
    }
    d
}

fn target(width: u32, height: u32, format: Format) -> Target {
    Target { width, height, tiling: Tiling::Linear, format }
}

/// The words of `truth` that writing `built` into it changes (TA +0xa0, the run's sync address, aside).
fn wrong(truth: &Snapshot, built: &smelt_cmd::Built) -> Vec<String> {
    let mut s = truth.clone();
    s.apply(built).expect("a place for every block");
    let mut out = Vec::new();
    for (name, w) in &truth.parts {
        for (i, (a, b)) in s.parts[name].iter().zip(w).enumerate().filter(|(i, (a, b))| a != b && (*name, *i) != ("TA", 0xa0 / 4)) {
            out.push(format!("{name} +{:#x}: built {a:08x}, captured {b:08x}", 4 * i));
        }
    }
    for (a, b) in s.bufs.iter().zip(&truth.bufs) {
        for (i, (x, y)) in a.words.iter().zip(&b.words).enumerate().filter(|(_, (x, y))| x != y) {
            out.push(format!("{:#x}: built {x:08x}, captured {y:08x}", a.va + 4 * i as u64));
        }
    }
    out
}

/// BGRA8 and RGBA8, rows as long as the width and longer: every word of the commands and buffers, from the 32x32 input.
#[test]
fn eight_bit_targets_in_rows() {
    let Some(sp) = data() else { return };
    let base = Snapshot::load_tri(&sp.join("sz32")).expect("sz32");
    use Format::{Bgra8, Rgba8};
    let (one, two) = ("capshare1/out", "capshare2/out");
    for (dir, run, w, h, row, f) in [(one, "t_bgra8_64x64", 64, 64, 64, Bgra8), (one, "at_bgra8_64x64", 64, 64, 64, Bgra8), (one, "t_bgra8_780x1740", 780, 1740, 780, Bgra8),
        (one, "at_bgra8_100x36", 100, 36, 128, Bgra8), (one, "at_bgra8_300x300", 300, 300, 320, Bgra8), (one, "at_bgra8_780x1740", 780, 1740, 800, Bgra8),
        (two, "t_bgra8_100x36", 100, 36, 100, Bgra8), (two, "at_rgba8_100x36", 100, 36, 128, Rgba8), (two, "at_rgba8_200x120", 200, 120, 224, Rgba8),
        (two, "at_rgba8_300x300", 300, 300, 320, Rgba8)] {
        let mut d = Desc::with_rows(target(w, h, f), row);
        d.draws[0].colour = 0xc396_5a21;
        d.check().unwrap_or_else(|e| panic!("{run}: {e}"));
        let mut s = base.clone();
        s.relocate(&Layout::vendor(&Target::new(32, 32)), &d.layout);
        s.apply(&build(&d, &base.parts["ctxG"], 0).unwrap()).unwrap();
        let t = Snapshot::load_capture(&sp.join(dir), run).unwrap();
        let mut n = 0;
        for b in &s.bufs {
            if let Some(k) = t.bufs.iter().find(|k| k.va == b.va && k.words.len() == b.words.len()) {
                n += 1;
                let bad = b.words.iter().zip(&k.words).position(|(x, y)| x != y);
                assert_eq!(bad, None, "{run}: buffer {:#x}", b.va);
            }
        }
        assert!(n > 20, "{run}: only {n} buffers matched");
        for (name, k) in &t.parts {
            for (i, (x, y)) in s.parts[name].iter().zip(k).enumerate().filter(|(i, _)| (*name, *i) != ("TA", 0xa0 / 4)) {
                assert_eq!(x, y, "{run}: {name} +{:#x}", 4 * i);
            }
        }
    }
}

/// RGBA16F and sRGB: every block `build_with_pass` makes for the pass, the partial-render program and the readback copy included.
#[test]
fn rgba16f_and_srgb_targets_in_rows() {
    let Some(sp) = data() else { return };
    let half = half_clear_words([0.1, 0.5, 2.5, -1.0]);
    let srgb = srgb_clear_words([0.1, 0.6, 0.9, 1.0]).unwrap();
    for (run, w, h, row, f) in [("cap30/out/t2_lin", 32, 32, 32, Format::Rgba16f), ("capshare1/out/t_rgba16f_104x32", 104, 32, 104, Format::Rgba16f),
        ("capshare1/out/t_rgba16f_780x1740", 780, 1740, 780, Format::Rgba16f), ("capshare1/out/t_srgb_64x64", 64, 64, 64, Format::Bgra8Srgb),
        ("capshare1/out/t_srgb_512x224", 512, 224, 512, Format::Bgra8Srgb), ("capshare1/out/t_srgb_780x1740", 780, 1740, 780, Format::Bgra8Srgb),
        ("capshare2/out/at_rgba16f_100x36", 100, 36, 112, Format::Rgba16f), ("capshare2/out/at_rgba16f_300x300", 300, 300, 304, Format::Rgba16f),
        ("capshare1/out/at_rgba16f_780x1740", 780, 1740, 784, Format::Rgba16f)] {
        let p = sp.join(run);
        if !p.with_extension("log").is_file() {
            continue;
        }
        let truth = Snapshot::load_capture(p.parent().unwrap(), p.file_name().unwrap().to_str().unwrap()).unwrap();
        let d = Desc::with_rows(target(w, h, f), row);
        let (format, clear) = if f == Format::Rgba16f { (AttFormat::Rgba16f, half) } else { (AttFormat::Bgra8Srgb, srgb) };
        let a = Attachment { format, load: LoadOp::Clear, store: true, memoryless: false, clear };
        let pr = d.programs.usc_tile_words;
        let pl = PassPlaces { render_data: d.programs.render_data, bg_data: d.programs.bg_data, eot_data: d.programs.eot_data, usc_word: 0, pr: Some((pr, 0xda_0001_d980)) };
        let b = build_with_pass(&d, &truth.parts["ctxG"], 0, &[a], &pl, None).unwrap_or_else(|e| panic!("{run}: {e}"));
        // The draw's colour is the capture's own (floats outside 0..1, or not whole bytes).
        let k = d.layout.consts + 0x20;
        let bad: Vec<String> = wrong(&truth, &b).into_iter().filter(|x| !(0..4).any(|i| x.starts_with(&format!("{:#x}:", k + 4 * i)))).collect();
        assert!(bad.is_empty(), "{run}: {bad:#?}");
    }
}

/// Image and sampler entries of every source job, rows as long as the width and longer.
#[test]
fn sources_in_rows() {
    let Some(sp) = data() else { return };
    let mut at = Allocator::default();
    let (image, samp) = (at.image().unwrap().1, at.sampler().unwrap().1);
    let (mut n, mut rows) = (0, std::collections::BTreeSet::new());
    for l in std::fs::read_to_string(sp.join("capshare1/jobs.txt")).unwrap().lines().filter(|l| l.contains(" tex=1 ")) {
        let kv = |k: &str| l.split(' ').find_map(|x| x.strip_prefix(k)).unwrap();
        let run = l.split(' ').next().unwrap();
        let out = std::fs::read_to_string(sp.join(format!("capshare1/out/{run}.out"))).unwrap();
        let f: Vec<&str> = out.lines().find(|l| l.starts_with("TEXLAYOUT") || l.starts_with("AHB texture")).unwrap().split(' ').collect();
        let pitch = match f.iter().position(|x| *x == "bytes") {
            Some(i) => f[i + 1].parse().unwrap(),
            None => u32::from_str_radix(&f.last().unwrap()[2..], 16).unwrap(),
        };
        let (w, h, tex) = (kv("texw=").parse().unwrap(), kv("texh=").parse().unwrap(), Tex::by_name(kv("texfmt=")).unwrap());
        let s = Snapshot::load_capture(&sp.join("capshare1/out"), run).unwrap();
        let words = |va, n| { let (i, k) = s.find(va, n).expect("texture-state page"); s.bufs[i].words[k..k + n].to_vec() };
        let e = words(image, 8);
        let va = e[2] as u64 | ((e[3] & 0xff) as u64) << 32;
        assert_eq!(sampled_image(w, h, va, tex, "rgba", Some(pitch)).unwrap().to_vec(), e, "{run}");
        let lin = (kv("filter=") == "linear") as u32;
        let want = sampler(&Sampler { mag: lin, min: lin, u: 2, v: 2, w: 2, aniso: 1, border: 4, ..Default::default() }).unwrap();
        assert_eq!(want.to_vec(), words(samp, 4), "{run} sampler");
        n += 1;
        rows.insert((kv("texfmt=").to_string(), w, pitch / tex.bpp().unwrap()));
    }
    println!("{n} sources: {rows:?}");
    assert!(n >= 25);
}

/// What no capture shows stays refused, by name.
#[test]
fn not_captured_stays_refused() {
    let e = |d: Desc| d.check().unwrap_err().to_string();
    assert!(e(Desc::with_rows(target(780, 1740, Format::Bgra8Srgb), 800)).contains("rows longer than its width"));
    assert!(e(Desc::with_rows(target(300, 300, Format::Rgba16f), 300)).contains("RGBA16F"), "captured in rows of 304 only");
    assert!(e(Desc::with_rows(target(200, 120, Format::Rgba16f), 208)).contains("RGBA16F"));
    assert!(e(Desc::with_rows(target(780, 1740, Format::Bgra8), 779)).contains("rows of 779"));
    assert!(e(Desc::new(target(100, 36, Format::Rgba16f))).contains("RGBA16F"));
    assert!(e(Desc::new(target(100, 36, Format::Bgra8Srgb))).contains("sRGB"));
    assert!(e(Desc::new(Target { tiling: Tiling::Optimal, ..target(64, 64, Format::Bgra8Srgb) })).contains("sRGB"));
    assert!(sampled_image(64, 64, 0x1000, Tex::Bgra8Srgb, "rgba", None).is_err());
    // Two clear words: `build` alone would write one.
    assert!(build(&Desc::new(target(104, 32, Format::Rgba16f)), &[0; 0xf8 / 4], 0).unwrap_err().to_string().contains("build_with_pass"));
    let half = |load| Attachment { format: AttFormat::Rgba16f, load, store: true, memoryless: false, clear: [0; 2] };
    assert!(pass_ok(&Desc::new(target(104, 32, Format::Rgba16f)), &[half(LoadOp::Clear)]).is_ok());
    assert!(pass_ok(&Desc::new(target(104, 32, Format::Rgba16f)), &[half(LoadOp::Load)]).is_err());
    assert!(pass_ok(&Desc::new(target(104, 32, Format::Rgba8)), &[half(LoadOp::Clear)]).is_err(), "the target names another format");
    let ios = ios_attachments(0);
    let big = target(780, 1740, Format::Bgra8);
    assert!(pass_ok(&Desc::new(big), &ios).is_ok());
    assert!(pass_ok(&Desc::new(big), &ios[..2]).is_err(), "2 attachments: this size is only captured with 3");
    assert!(pass_ok(&Desc::with_rows(big, 800), &ios).is_ok());
    let small = target(300, 300, Format::Bgra8);
    assert!(pass_ok(&Desc::with_rows(small, 320), &ios).is_ok() && pass_ok(&Desc::new(small), &ios).is_err(), "captured in rows of 320 only");
    assert!(pass_ok(&Desc::with_rows(target(100, 36, Format::Bgra8), 128), &ios[..2]).is_err(), "2 attachments: no capture in longer rows");
    assert!(pass_ok(&Desc::with_rows(target(200, 120, Format::Bgra8), 224), &ios).is_err(), "this size is only captured alone");
    let load = Attachment { load: LoadOp::Load, ..ios[0] };
    assert!(pass_ok(&Desc::with_rows(big, 800), &[load]).is_err());
}

/// A level of an image as colour 0 (capui1 `g_*`, uncompressed, cleared): the 3D command of a target in the texture unit's order, word for word, where one in rows has two others. The end-of-tile program names the
/// level's address and has the bits of a target in rows.
#[test]
fn a_target_in_the_texture_units_order() {
    let Some(sp) = data().filter(|d| d.join("capui1/out/g_256x112_1of6.log").is_file()) else { return };
    let size = |off: usize| matches!(off, 0x68..=0x88 | 0xf8..=0x10c);
    for (run, w, h) in [("g_256x112_1of6", 256, 112), ("g_128x56_2of6", 128, 56), ("g_16x7_5of6", 16, 7), ("g_52x16_1of3", 52, 16), ("g_112x168_1of4", 112, 168)] {
        let t = Snapshot::load_capture(&sp.join("capui1/out"), run).unwrap();
        let d = Desc::in_texture_order(w, h);
        let (ours, rows) = (build::d3(&d).words, build::d3(&Desc::new(d.target)).words);
        let differ = |a: &[u32]| (0..a.len()).filter(|&i| size(4 * i) && a[i] != t.parts["3D"][i]).map(|i| 4 * i).collect::<Vec<_>>();
        // 52 and 112 are no powers of two: +0x10c has the rounded width, and such a target is refused.
        let wide: &[usize] = if w.is_power_of_two() { &[] } else { &[0x10c] };
        assert_eq!(differ(&ours), wide, "{run}");
        assert_eq!(differ(&rows), [&[0xf8][..], if h > 128 { &[0xfc] } else { &[] }, wide].concat(), "{run}: what makes the difference to rows");
        if w.is_power_of_two() { assert_eq!(t.parts["3D"][0x10c / 4], w - 1, "{run}") }
        assert_eq!(Desc { force: true, ..d }.check().is_err(), !w.is_power_of_two(), "{run}");
    }
    let mut d = Desc::in_texture_order(64, 64);
    d.target.format = Format::Rgba16f;
    assert!(d.check().unwrap_err().to_string().contains("texture unit's order"), "RGBA16F was never captured so");
    // The last pixel of 512x448 lies behind the 512 * 448th: the memory is that of the rounded sides.
    assert_eq!((Desc::in_texture_order(512, 448).layout.image_size, Desc::in_texture_order(128, 64).layout.image_size), (0x10_0000, 0x8000));
}
