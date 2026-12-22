//! Two captures that differ in one setting: every word of every buffer and command, with moved addresses taken out.

use crate::cap::{Cap, Mapping};

/// Mappings of `a` and `b` that belong together: the longest common run of (length, flags, heap) in call order.
fn align(a: &[Mapping], b: &[Mapping]) -> Vec<(u64, u64, u64)> {
    let same = |x: &Mapping, y: &Mapping| (x.len, x.flags, x.va >> 32) == (y.len, y.flags, y.va >> 32);
    let w = b.len() + 1;
    let mut t = vec![0u32; (a.len() + 1) * w];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            t[i * w + j] = if same(&a[i], &b[j]) { 1 + t[(i + 1) * w + j + 1] } else { t[(i + 1) * w + j].max(t[i * w + j + 1]) };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < a.len() && j < b.len() {
        if same(&a[i], &b[j]) {
            out.push((a[i].va, b[j].va, a[i].len));
            i += 1;
            j += 1;
        } else if t[(i + 1) * w + j] >= t[i * w + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// The differing words: (place in `a`, word in `a`, word in `b`), and how many differed only by a moved address.
/// `pixels`: the addresses (in `a`, in `b`) of the buffers that hold pixels; their contents are not compared.
pub fn diff(a: &Cap, b: &Cap, pixels: &[(u64, u64)]) -> (Vec<(String, u32, u32)>, usize) {
    let mut to = align(&a.maps, &b.maps);
    // Buffers inside a reservation (the texture-state pages) are not in the list and never move.
    to.extend(a.snap.bufs.iter().filter(|x| !a.maps.iter().any(|m| m.va == x.va)).map(|x| (x.va, x.va, 4 * x.words.len() as u64)));
    to.extend(pixels.iter().map(|&(x, y)| (x, y, 4096)));
    // An address in a word: its low 32 bits, or the whole offset shifted right as the streams and records hold it.
    let moved = |x: u32, y: u32| {
        [0u32, 2, 3, 4, 8].iter().any(|s| {
            to.iter().any(|&(va, vb, len)| {
                if va == vb {
                    return false;
                }
                let lo = (x as u64) << s;
                [va & 0xffff_ffff, va & 0xff_ffff_ffff].iter().zip([vb & 0xffff_ffff, vb & 0xff_ffff_ffff]).any(|(&p, q)| {
                    let o = lo.wrapping_sub(p >> s << s);
                    o < len && (q + o) >> s == y as u64
                })
            })
        })
    };
    let (mut out, mut n) = (Vec::new(), 0);
    let mut block = |what: String, base: u64, x: &[u32], y: &[u32]| {
        for (i, (&p, &q)) in x.iter().zip(y).enumerate().filter(|(_, (p, q))| p != q) {
            if moved(p, q) { n += 1 } else { out.push((format!("{what} {:#x}", base + 4 * i as u64), p, q)) }
        }
    };
    for (name, _) in smelt_cmd::snap::PARTS {
        block(name.into(), 0, a.part(name), b.part(name));
    }
    for x in a.snap.bufs.iter().filter(|x| !pixels.iter().any(|p| p.0 == x.va)) {
        let Some(&(_, vb, _)) = to.iter().find(|t| t.0 == x.va) else { continue };
        if let Some(y) = b.snap.bufs.iter().find(|y| y.va == vb) {
            block("buffer".into(), x.va, &x.words, &y.words);
        }
    }
    (out, n)
}
