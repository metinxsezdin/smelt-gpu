//! capfbc (2026-12-18): the vendor's staging -> optimal texture copy, word for word (va.pre = dump at the transfer
//! kick; l_*.log = the 137.4 command). Reads $PVRSP/capfbc/out at run time, skips if absent.
use smelt_cmd::upload::*;

fn load(p: &str) -> Option<Vec<(u64, Vec<u8>)>> {
    let d = std::fs::read(p).ok()?;
    let (mut o, mut v) = (0, Vec::new());
    let q = |o: usize| u64::from_le_bytes(d[o..o + 8].try_into().unwrap());
    while o + 24 <= d.len() {
        let (va, n) = (q(o), q(o + 8) as usize);
        v.push((va, d[o + 24..o + 24 + n].to_vec()));
        o += 24 + n;
    }
    Some(v)
}
fn rd(m: &[(u64, Vec<u8>)], a: u64, n: usize) -> Vec<u32> {
    let (va, x) = m.iter().find(|(va, x)| *va <= a && a + 4 * n as u64 <= va + x.len() as u64).expect("mapped");
    let o = (a - va) as usize;
    (0..n).map(|i| u32::from_le_bytes(x[o + 4 * i..o + 4 * i + 4].try_into().unwrap())).collect()
}

#[test]
fn capfbc_upload_words() {
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let mut seen = 0;
    for (n, w, f, fbc) in [("bgra8_8", 8, UpFormat::Bgra8, true), ("bgra8_16", 16, UpFormat::Bgra8, true),
                           ("bgra8_32", 32, UpFormat::Bgra8, true), ("rgba16f_16", 16, UpFormat::Rgba16f, true),
                           ("u_nocomp", 16, UpFormat::Bgra8, false), ("u_mutable", 16, UpFormat::Bgra8, false)] {
        let Some(m) = load(&format!("{sp}/capfbc/out/v_{n}.va.pre")) else { continue };
        seen += 1;
        let d = rd(&m, 0xda_0001_f080, 3); // PDS data: DMA of the stream base
        assert_eq!(d[2], 0x9000_0001, "{n}");
        let base = (d[1] as u64) << 32 | d[0] as u64;
        let s = rd(&m, base, 1)[0];
        let st = rd(&m, base + 0x80, 19);
        let src_index = s & 0xffff;
        let src = rd(&m, 0xf0_4000_0000 + 16 * src_index as u64, 10);
        let src_va = (src[3] as u64 & 0xff) << 32 | src[2] as u64;
        let img = rd(&m, 0xf0_0001_0020, 8); // the sampled view of the same image
        let dest = if fbc { Dest::Fbc(((rd(&m, 0xec_0000_0010, 1)[0] & !1) as u64) << 8) }
                   else { Dest::Plain((img[3] as u64 & 0xff) << 32 | img[2] as u64) };
        let u = upload(w, w, f, src_va, src_index, dest, (st[13], st[14], st[16])).unwrap();
        assert_eq!(s, u.stream0, "{n} stream +0");
        assert_eq!(st, u.stream.to_vec(), "{n} stream +0x80");
        assert_eq!(src, u.src_state.to_vec(), "{n} source state");
        assert_eq!(u.fbc_entry.map(|e| e.to_vec()), fbc.then(|| rd(&m, 0xec_0000_0010, 4)), "{n} FBC entry 1");
        // command from the log run of the same job (u_mutable has none)
        if let Ok(log) = std::fs::read_to_string(format!("{sp}/capfbc/out/l_{n}.log")) {
            let hex = log.lines().find(|l| l.starts_with("PTR 137.4 +40")).unwrap().split(' ').nth(4).unwrap();
            let c: Vec<u32> = (0..14).map(|i| u32::from_str_radix(&hex[8 * i..8 * i + 8], 16).unwrap().swap_bytes()).collect();
            let sv = (c[7] as u64) << 32 | c[6] as u64;
            assert_eq!(c, tdm_command(0x80_0002_2000, sv - 0x80).to_vec(), "{n} command");
        }
    }
    if seen == 0 { eprintln!("skipped: no capfbc captures under {sp}"); }
}

/// captw: the plain-destination copy at every captured shape, all stream and source-state words (non-square sizes).
#[test]
fn captw_upload_words() {
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let mut seen = 0;
    for (n, w, h, f) in [("bgra8_8x8", 8, 8, UpFormat::Bgra8), ("bgra8_16x8", 16, 8, UpFormat::Bgra8), ("bgra8_8x16", 8, 16, UpFormat::Bgra8),
                         ("bgra8_32x16", 32, 16, UpFormat::Bgra8), ("bgra8_64x16", 64, 16, UpFormat::Bgra8), ("bgra8_32x32", 32, 32, UpFormat::Bgra8),
                         ("bgra8_64x64", 64, 64, UpFormat::Bgra8), ("rgba16f_16x16", 16, 16, UpFormat::Rgba16f)] {
        let Some(m) = load(&format!("{sp}/captw/out/v_{n}.va.pre")) else { continue };
        seen += 1;
        let d = rd(&m, 0xda_0001_f080, 2);
        let base = (d[1] as u64) << 32 | d[0] as u64;
        let s = rd(&m, base, 1)[0];
        let st = rd(&m, base + 0x80, 19);
        let src = rd(&m, 0xf0_4000_0000 + 16 * (s & 0xffff) as u64, 10);
        let img = rd(&m, 0xf0_0001_0020, 8);
        let dest = Dest::Plain((img[3] as u64 & 0xff) << 32 | img[2] as u64);
        let u = upload(w, h, f, (src[3] as u64 & 0xff) << 32 | src[2] as u64, s & 0xffff, dest, (st[13], st[14], st[16])).unwrap();
        assert_eq!((s, st, src), (u.stream0, u.stream.to_vec(), u.src_state.to_vec()), "{n}");
    }
    if seen == 0 { eprintln!("skipped: no captw captures under {sp}"); }
}

/// capfbc2: the FBC-destination copy of non-square (and 64x64) textures, every stream, source-state and FBCDC entry 1 word.
#[test]
fn capfbc2_upload_words() {
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let mut seen = 0;
    for (w, h, f) in [(16, 8, UpFormat::Bgra8), (8, 16, UpFormat::Bgra8), (32, 16, UpFormat::Bgra8), (16, 32, UpFormat::Bgra8),
                      (64, 16, UpFormat::Bgra8), (16, 64, UpFormat::Bgra8), (64, 64, UpFormat::Bgra8), (32, 16, UpFormat::Rgba16f)] {
        let n = format!("{}_{w}x{h}", if f == UpFormat::Bgra8 { "bgra8" } else { "rgba16f" });
        let Some(m) = load(&format!("{sp}/capfbc2/out/v_{n}.va.pre")) else { continue };
        seen += 1;
        let d = rd(&m, 0xda_0001_f080, 3);
        assert_eq!(d[2], 0x9000_0001, "{n}");
        let base = (d[1] as u64) << 32 | d[0] as u64;
        let s = rd(&m, base, 1)[0];
        let st = rd(&m, base + 0x80, 19);
        let src = rd(&m, 0xf0_4000_0000 + 16 * (s & 0xffff) as u64, 10);
        let e = rd(&m, 0xec_0000_0010, 4);
        let dest = Dest::Fbc(((e[0] & !1) as u64) << 8);
        let u = upload(w, h, f, (src[3] as u64 & 0xff) << 32 | src[2] as u64, s & 0xffff, dest, (st[13], st[14], st[16])).unwrap();
        assert_eq!((s, st, src, Some(e)), (u.stream0, u.stream.to_vec(), u.src_state.to_vec(), u.fbc_entry.map(|x| x.to_vec())), "{n}");
    }
    if seen == 0 { eprintln!("skipped: no capfbc2 captures under {sp}"); }
    // min side vs area undecided for FBCDC entry 1 bit 31: refused where they differ
    assert!(upload(32, 8, UpFormat::Bgra8, 0x1000, 1, Dest::Fbc(0x8000_0000), (0, 0, 0)).is_err());
    assert!(upload(8, 64, UpFormat::Bgra8, 0x1000, 1, Dest::Fbc(0x8000_0000), (0, 0, 0)).is_err());
}

/// u_nocomp / u_mutable: the texture memory after the copy holds plain twiddled texels (no FBC), Z order.
#[test]
fn capfbc_plain_twiddle() {
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    for n in ["u_nocomp", "u_mutable"] {
        let Some(m) = load(&format!("{sp}/capfbc/out/v_{n}.va.ta3d")) else { continue };
        let img = rd(&m, 0xf0_0001_0020, 8);
        assert_eq!(img[7] & 0x2_0000, 0, "{n}: no FBC bit");
        let va = (img[3] as u64 & 0xff) << 32 | img[2] as u64;
        let t = rd(&m, va, 256);
        for y in 0..16 { for x in 0..16 {
            assert_eq!(t[twiddle_index(x, y, 16, 16).unwrap() as usize], 0xff00_0000 | x << 16 | y << 8 | (y * 16 + x) & 255, "{n} ({x},{y})");
        } }
    }
}

/// captw (2026-12-18): every texel of 8 uncompressed optimal textures (BGRA8 8x8 16x8 8x16 32x16 64x16 32x32 64x64,
/// RGBA16F 16x16) at the image-state VA, plus capfbc u_nocomp 16x16, reproduced by `twiddle_index`.
#[test]
fn captw_twiddle_all_shapes() {
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let mut seen = 0;
    let mut cases: Vec<(String, u32, u32, bool)> = ["8x8", "16x8", "8x16", "32x16", "64x16", "32x32", "64x64"].iter().map(|s| {
        let (w, h) = s.split_once('x').unwrap();
        (format!("{sp}/captw/out/v_bgra8_{s}.va.ta3d"), w.parse().unwrap(), h.parse().unwrap(), false)
    }).collect();
    cases.push((format!("{sp}/captw/out/v_rgba16f_16x16.va.ta3d"), 16, 16, true));
    cases.push((format!("{sp}/capfbc/out/v_u_nocomp.va.ta3d"), 16, 16, false));
    for (p, w, h, f16) in cases {
        let Some(m) = load(&p) else { continue };
        seen += 1;
        let img = rd(&m, 0xf0_0001_0020, 8);
        assert_eq!(img[7] & 0x2_0000, 0, "{p}: no FBC bit");
        assert_eq!((img[0] >> 27 | (img[1] & 0x3ff) << 5, img[1] >> 10 & 0x3fff), (w - 1, h - 1), "{p}: descriptor size");
        let va = (img[3] as u64 & 0xff) << 32 | img[2] as u64;
        let wpt = if f16 { 2 } else { 1 };
        let t = rd(&m, va, (w * h) as usize * wpt);
        for y in 0..h { for x in 0..w {
            let i = twiddle_index(x, y, w, h).unwrap() as usize * wpt;
            let v = (y * w + x) & 255;
            if f16 { // R=x/255 G=y/255 B=idx/255 A=1 as halves (x, y < 64 here)
                let want = [h16(x), h16(y), h16(v), 0x3c00];
                let got = [t[i] & 0xffff, t[i] >> 16, t[i + 1] & 0xffff, t[i + 1] >> 16];
                assert_eq!(got.to_vec(), want.to_vec(), "{p} ({x},{y})");
            } else {
                assert_eq!(t[i], 0xff00_0000 | x << 16 | y << 8 | v, "{p} ({x},{y})");
            }
        } }
    }
    if seen == 0 { eprintln!("skipped: no captw captures under {sp}"); }
}

/// k/255 as an IEEE half (k < 256, normal range, round to nearest even).
fn h16(k: u32) -> u32 {
    if k == 0 { return 0; }
    let f = (k as f32 / 255.0).to_bits();
    let (e, m) = ((f >> 23) + 15 - 127, f & 0x7f_ffff);
    let mut r = e << 10 | m >> 13;
    let rem = m & 0x1fff;
    if rem > 0x1000 || (rem == 0x1000 && r & 1 == 1) { r += 1; }
    r
}
