//! examples/luma.rs offline: the job made of capluma's `ios` capture (and of lumaios' captures where they are), and what is sent.
//! Needs `$PVRSP`; skips without it.

#[path = "../examples/luma.rs"]
mod luma;

use luma::{judge, load, prepare, save, send, End, Job, Want, CONTEXT, PROGRAMS, STREAM};

use smelt_kmd::{Device, Recorder};
use std::path::PathBuf;

fn cap(name: &str) -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var("PVRSP").ok()?).join(name);
    d.join("out").is_dir().then_some(d)
}
fn at(j: &Job, a: u64) -> Option<u32> {
    j.snap.find(a, 1).map(|(b, i)| j.snap.bufs[b].words[i])
}
fn jobs() -> Vec<(String, Job)> {
    let mut v = vec![];
    if let Some(c) = cap("capluma") { v.push(("capluma ios".into(), prepare(&c, "ios", 1).unwrap())) }
    if let Some(c) = cap("lumaios") {
        for n in ["l_16f", "l_8", "l_16f_box", "l_16f_one", "l_16f_big"] { v.push((format!("lumaios {n}"), prepare(&c, n, 1).unwrap())) }
    }
    v
}

/// Our stream and programs lie where the capture had nothing, name each other, and the vendor's are gone; no result is in memory before the kick but for the
/// words that must stay as they are.
#[test]
fn the_job_is_ours() {
    for (n, j) in jobs() {
        let w: Vec<u32> = (0..80).map(|i| at(&j, STREAM + 4 * i).unwrap()).collect();
        assert_eq!((w[0], w[1], w[2]), (w[0], (PROGRAMS + 0x80 - smelt_cmd::pds::PDS_HEAP) as u32 | 2, (PROGRAMS - smelt_cmd::pds::PDS_HEAP) as u32), "{n}");
        assert_eq!(w[33], (PROGRAMS + 0x180 - smelt_cmd::pds::PDS_HEAP) as u32 | 2, "{n}");
        assert_eq!((w[11] & 0xff, w[14], w[15]), (w[11], 0x1009, 0x01f0_7c00), "{n}: the first kernel's block");
        assert_eq!((w[72], w[72 - 8]), (0, 0xd800_0002), "{n}: nine blocks");
        // The capture's own stream is nowhere any more.
        let streams = j.snap.bufs.iter().filter(|b| b.va >> 32 == 0x80 && b.flags >> 32 == 0).flat_map(|b| b.words.chunks(8)).filter(|c| c.len() == 8 && c[0] == 0xd800_0002).count();
        assert_eq!(streams, 1, "{n}");
        let (good, all, _) = judge(&j.want, &|a| at(&j, a));
        let stay: usize = j.want.iter().map(|w| match w { Want::Words(_, w) if w.len() < 100 => w.len(), Want::Words(_, w) => w.len() - 2049, _ => 0 }).sum();
        println!("LUMA {n}: {good} of {all} results before the kick, {:x?}", j.fw);
        assert!(good >= stay && good <= stay + 4, "{n}: {good} {stay} {all}");
    }
}

#[test]
fn a_job_survives_its_files() {
    let Some((_, j)) = jobs().into_iter().next() else { return println!("skip: no capluma") };
    let d = std::env::temp_dir().join(format!("luma-test-{}", std::process::id()));
    save(&j, &d).unwrap();
    let k = load(&d).unwrap();
    std::fs::remove_file(d.join("job.va")).unwrap();
    std::fs::remove_file(d.join("job.txt")).unwrap();
    std::fs::remove_dir(&d).unwrap();
    assert!(j.snap.bufs == k.snap.bufs && (j.stream, j.fw, &j.hidden, &j.want) == (k.stream, k.fw, &k.hidden, &k.want));
}

/// One kick, of our command, in a context with the logs' data; the GPU-only buffers and the texture states as `draw` has them. The recorder draws nothing, so
/// the results are those from before.
#[test]
fn one_kick_is_sent() {
    for (n, j) in jobs() {
        let r = Recorder::new(false);
        let packets = r.packets.clone();
        let dev = Device::connect(Box::new(r)).unwrap();
        let before = judge(&j.want, &|a| at(&j, a));
        let End::Done { good, all, .. } = send(&dev, &j, (u64::MAX, u64::MAX)).unwrap() else { panic!("{n}: a hang") };
        assert_eq!((good, all), (before.0, before.1), "{n}");
        dev.close().unwrap();
        let p = packets.borrow();
        assert_eq!(p.iter().filter(|p| (p.group, p.func) == (129, 8)).count(), 1, "{n}");
        assert_eq!(p.iter().filter(|p| (p.group, p.func) == (129, 0)).count(), 1, "{n}");
        // What the CPU cannot fill starts as zeros: every buffer without the CPU's bits, but for the spill buffer.
        let flags: Vec<u64> = p.iter().filter(|p| (p.group, p.func) == (smelt_kmd::abi::PMR_NEW_RAM.group, smelt_kmd::abi::PMR_NEW_RAM.func))
            .map(|p| u64::from_le_bytes(p.input[..8].try_into().unwrap())).filter(|f| f & 0x30 == 0).collect();
        assert_eq!((flags.len(), flags.iter().filter(|&&f| f & luma::ZEROED == 0).copied().collect::<Vec<_>>()), (j.hidden.len(), vec![0x4_0303]), "{n}");
        assert!(!p.iter().any(|p| [130, 137].contains(&p.group) && p.func != 0 && p.func < 5 && p.group == 137 || (p.group, p.func) == (130, 10)), "{n}: only a compute kick");
    }
}

/// No fence: a hang, and nothing is taken down.
#[test]
fn a_hang_frees_nothing() {
    let Some((_, j)) = jobs().into_iter().next() else { return println!("skip: no capluma") };
    let r = Recorder::new(false).unsignalled();
    let packets = r.packets.clone();
    let dev = Device::connect(Box::new(r)).unwrap();
    assert!(matches!(send(&dev, &j, (5_000, 20_000)).unwrap(), End::Hang(_, None)));
    let p = packets.borrow();
    let k = p.iter().position(|p| (p.group, p.func) == (129, 8)).unwrap();
    assert!(p[k + 1..].is_empty(), "{:?}", p[k + 1..].iter().map(|p| (p.group, p.func)).collect::<Vec<_>>());
    drop(p);
    std::mem::forget(dev);
}

/// A fence after the limit is a hang too, but its results are told.
#[test]
fn a_late_fence_keeps_its_results() {
    let Some((_, j)) = jobs().into_iter().next() else { return println!("skip: no capluma") };
    let dev = Device::connect(Box::new(Recorder::new(false))).unwrap();
    let End::Hang(_, Some((good, all, _))) = send(&dev, &j, (0, 0)).unwrap() else { panic!("not late, or without results") };
    assert_eq!((good, all), (6143, 8192));
    std::mem::forget(dev);
}

#[test]
fn overlapping_buffers_are_refused() {
    let Some((_, mut j)) = jobs().into_iter().next() else { return println!("skip: no capluma") };
    luma::apart(&j).unwrap();
    j.hidden.push((STREAM - 0x1000, 0x1004, 3));
    assert!(luma::apart(&j).unwrap_err().contains("overlap"));
}

/// The context's data against every log of a compute context (the first of its three).
#[test]
fn the_context_is_the_logs() {
    let Some(c) = cap("capluma") else { return println!("skip: no capluma") };
    let mut n = 0;
    for f in std::fs::read_dir(c.join("out")).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "log")) {
        let t = std::fs::read(&f).unwrap();
        let t = String::from_utf8_lossy(&t);
        let hex = t.lines().find_map(|l| l.strip_prefix("PTR 129.0 +16 ")?.split(' ').nth(1)).unwrap();
        let w: Vec<u32> = hex.as_bytes()[..240].chunks(8).map(|c| u32::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap().swap_bytes()).collect();
        assert_eq!(w, CONTEXT, "{}", f.display());
        n += 1;
    }
    println!("LUMA {n} logs");
}

/// What the kernels do, against the phone: with capluma's own picture the model gives the first word, the last and the sum its `ios` run printed.
#[test]
fn the_model_is_what_the_phone_gave() {
    let Some(c) = cap("capluma") else { return println!("skip: no capluma") };
    let mut m = vec![0; 8192];
    luma::shaped(&mut m, 2, &luma::capluma_texel);
    let out = std::fs::read_to_string(c.join("out/ios.out")).unwrap();
    assert!(out.contains(&format!("WORDS first {:#010x} last {:#010x} sum {:#010x}\n", m[0], m[2047], m[4096])), "{:#x} {:#x} {:#x}", m[0], m[2047], m[4096]);
}

/// The same of iOS's own kernels: with lumaios' pictures and boxes the model gives the sums the phone printed (six digits), in all five jobs.
#[test]
fn the_model_of_ioss_kernels_is_what_the_phone_gave() {
    let Some(c) = cap("lumaios") else { return println!("skip: no lumaios") };
    for (n, area, g, half) in [("l_16f", [0, 0, 280, 12], 2, true), ("l_8", [0, 0, 280, 12], 2, false), ("l_16f_box", [3, 1, 201, 11], 2, true),
        ("l_16f_one", [0, 0, 196, 10], 1, true), ("l_16f_big", [100, 5, 600, 37], 2, true)] {
        let m = luma::lumas(&|x, y, c| luma::texel_value(luma::lumaios_level(x, y, c), c == 3, half), area, g);
        let out = std::fs::read_to_string(c.join(format!("out/{n}.out"))).unwrap();
        let mut lines = 0;
        for l in out.lines().filter_map(|l| l.strip_prefix("WORDS ")) {
            let mut f = l.split(' ');
            let i = match f.next().unwrap() { "group0" => 0, "group1" => 1, _ => g as usize };
            for (got, want) in f.take(4).map(|x| x.parse::<f64>().unwrap()).zip(m[i]) { assert!((got - want).abs() <= want * 6e-6, "{n} {l}: {want}") }
            lines += 1;
        }
        assert_eq!(lines, g + 1, "{n}");
    }
}

/// Every result, and the picture, lies in a buffer the GPU does not cache.
#[test]
fn results_are_in_uncached_memory() {
    for (n, j) in jobs() {
        for w in &j.want {
            let (Want::Words(a, _) | Want::Floats(a, _, _)) = w;
            assert_eq!(luma::mapped(&j.snap.bufs[j.snap.find(*a, 1).unwrap().0]), 0x33, "{n} {a:#x}");
        }
        assert!(j.snap.bufs.iter().all(|b| [0x33, 0x333, 0x133, 0x1833].contains(&(luma::mapped(b) & 0xffff)) && luma::mapped(b) & 0x33 == 0x33), "{n}");
    }
}

/// A BGRA8 texel is read as a half float: the three sums of the run luma-l_8 that exact 255ths miss come out to the bit, and all twelve within the model.
/// Picture 2 was made to tell the two apart in every sum of the colours.
#[test]
fn a_texel_of_bgra8_is_read_as_a_half_float() {
    let of = |p: u32, half: bool| luma::lumas(&move |x, y, c| {
        let l = luma::new_level(p, x, y, c);
        if half { luma::texel_value(l, c == 3, false) } else if c == 3 { 128.0 / 255.0 } else { l as f64 * 3.0 / 255.0 }
    }, [5, 1, 280 - 9, 12 - 1], 2);
    let m = of(1, true);
    assert_eq!([m[0][1], m[1][1], m[2][1]].map(|v| v as f32), [905.06591796875, 34.18115234375, 939.2470703125]);
    let (m, e) = (of(2, true), of(2, false));
    for (m, e) in m.iter().zip(&e) { for c in 0..3 { assert!((m[c] - e[c]).abs() > 1.5e-4 * e[c], "{} {}", m[c], e[c]) } }
    assert_eq!([0.0, 1.0, 0.5, 128.0 / 255.0].map(luma::half_of), [0.0, 1.0, 0.5, 1028.0 / 2048.0]);
}

#[test]
fn half_floats_of_64ths() {
    assert_eq!([0, 1, 32, 48, 63, 64].map(luma::half64), [0, 0x2400, 0x3800, 0x3a00, 0x3be0, 0x3c00].map(|x: u16| x));
}
