//! own_hm BASE [OUT]: the own pair vp_hm + p_hm (compiler tests own_pair_hm) over a mkk03 base of the HM1 vendor capture
//! (linear 32x32 RGBA8, same pair; vendor data, scratchpad only). Step 1: decode the base's draw (VDM stream, PDS
//! data blocks, vertex fetch, uniform DMAs) and print it. With OUT and HM_JSON (SMELT_HM_OUT of own_pair_hm) and
//! EXPECT_JSON (pvr/sh/expect_hm.py): write our input = the base with our vertex and per-pixel USC programs (same
//! addresses, same lengths), our matrix placement (shared DMA destination S4 instead of the vendor's S3), our matrix,
//! vertices and colours; the fetch words stay the base's, which equal ours (float4 ao0, half4 ao4, stride 32).
//! Every changed word is printed (`DIFF`). Writer as own_input.rs (`write`).
use smelt_cmd::draws::{decode_pds_data, PDS};
use smelt_cmd::snap::Snapshot;
use std::path::Path;

const STREAM: u64 = 0xeb_0000_2000;
const GEN: u64 = 0x80_0000_0000;

fn rd(s: &Snapshot, a: u64, n: usize) -> Option<Vec<u32>> {
    s.find(a, n)
        .map(|(i, at)| s.bufs[i].words[at..at + n].to_vec())
}

fn main() -> Result<(), String> {
    let a: Vec<String> = std::env::args().collect();
    let snap = Snapshot::load_tri(Path::new(&a[1]))?;
    let r = |a: u64, n: usize| rd(&snap, a, n).ok_or(format!("{a:#x} +{n} not in base"));
    let s = r(STREAM, 40)?;
    println!("stream {:08x?}", s);
    let st = GEN + ((s[18] as u64) << 2);
    let full = r(st, 23)?;
    println!("state {st:#x} {:08x?}", full);
    for (nm, off) in [("shared", s[4]), ("frag", full[4]), ("vs", s[24])] {
        if off == 0 {
            println!("{nm}: none");
            continue;
        }
        let w = r(PDS + off as u64, 24)?;
        println!("{nm} data @{off:#x}: {:08x?}", w);
        println!("   decoded {:x?}", decode_pds_data(&w));
    }
    let Some(out) = a.get(2) else { return Ok(()) };
    let num = |t: &str, k: &str| -> Vec<f64> {
        let i = t.find(&format!("\"{k}\"")).unwrap();
        let j = t[i..].find('[').unwrap() + i;
        let mut d = 0;
        let mut e = j;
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
    };
    let hm = std::fs::read_to_string(std::env::var("HM_JSON").map_err(|_| "HM_JSON")?)
        .map_err(|e| e.to_string())?;
    let ex = std::fs::read_to_string(std::env::var("EXPECT_JSON").map_err(|_| "EXPECT_JSON")?)
        .map_err(|e| e.to_string())?;
    let vs: Vec<u32> = num(&hm, "vs").iter().map(|&x| x as u32).collect();
    let pix: Vec<u32> = num(&hm, "pix").iter().map(|&x| x as u32).collect();
    let sh = num(&hm, "shared");
    if sh.len() != 4 || sh[1] != 0.0 || sh[2] != 16.0 {
        return Err(format!(
            "shared DMAs {sh:?}: one 16-word matrix DMA expected"
        ));
    }
    let dst = sh[3] as u32;
    let mut o = snap.clone();
    let mut n = 0;
    let mut put = |o: &mut Snapshot, a: u64, w: &[u32], what: &str| -> Result<(), String> {
        let (i, at) = o.find(a, w.len()).ok_or(format!("{what}: {a:#x}"))?;
        for (k, &x) in w.iter().enumerate() {
            let y = &mut o.bufs[i].words[at + k];
            if *y != x {
                println!(
                    "DIFF {what} va {:#x} {:08x} {:08x}",
                    a + 4 * k as u64,
                    *y,
                    x
                );
                n += 1;
            }
            *y = x;
        }
        Ok(())
    };
    // programs: vertex (vs PDS data DOUTU) and per-pixel (0xed entry -> descriptor DOUTU); same lengths as the base's
    let vsd = r(PDS + s[24] as u64, 16)?;
    let usc_vs = 0xe0_0000_0000u64 + ((vsd[12] as u64) << 2);
    let ed = r(0xed_0000_0000 + 16 * (full[5] & 0xfff) as u64, 4)?;
    let pd = r(PDS + ((ed[0] as u64) << 4), 2)?;
    let usc_pix = 0xe0_0000_0000u64 + ((pd[0] as u64) << 2);
    let len = |a: u64| {
        let w = rd(&snap, a, 96).unwrap();
        (0..95).find(|&i| w[i] == 0 && w[i + 1] == 0).unwrap_or(96)
    };
    if vsd[12] != 0x92520 || len(usc_vs) != vs.len() {
        return Err(format!(
            "vertex program slot {:#x} len {} vs ours {}",
            usc_vs,
            len(usc_vs),
            vs.len()
        ));
    }
    if len(usc_pix) < pix.len() {
        return Err(format!(
            "per-pixel slot {usc_pix:#x} len {} < ours {}",
            len(usc_pix),
            pix.len()
        ));
    }
    let hi: u32 = hm
        .split("\"doutu_hi\":")
        .nth(1)
        .unwrap()
        .split(',')
        .next()
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    if pd[1] != hi {
        return Err("per-pixel DOUTU hi word differs".into());
    }
    put(&mut o, usc_vs, &vs, "vertex USC (compiler vertex.rs)")?;
    let mut pw = pix.clone();
    pw.resize(len(usc_pix), 0);
    put(&mut o, usc_pix, &pw, "per-pixel USC (compiler varying.rs)")?;
    // shared PDS data: the matrix DMA (first DOUTD, ctrl at +8) to S`dst`; records DMA (S0, 3 words) unchanged
    let sd = PDS + s[4] as u64;
    let c = r(sd + 8, 1)?[0];
    if c != 0x1000_6010 {
        return Err(format!("base matrix DMA control {c:08x}"));
    }
    put(
        &mut o,
        sd + 8,
        &[0x1000_0010 | dst << 13],
        "shared PDS data: matrix DMA to S(4n)",
    )?;
    // data: matrix (columns), vertices (stride 32: pos float4 +0, q float2 +16 unread, colour half4 +24)
    let f = |x: f64| (x as f32).to_bits();
    let h = |x: f64| {
        let b = (x as f32).to_bits();
        if x == 0.0 {
            0
        } else {
            ((((b >> 23) & 0xff) as i32 - 127 + 15) as u32) << 10
                | (b >> 13 & 0x3ff)
                | (b >> 16 & 0x8000)
        }
    };
    let m = num(&ex, "M");
    put(
        &mut o,
        0x80_0037_0000,
        &m.iter().map(|&x| f(x)).collect::<Vec<_>>(),
        "uniform buffer: matrix",
    )?;
    let (pos, col) = (num(&ex, "POS"), num(&ex, "COL"));
    for v in 0..3 {
        let mut w: Vec<u32> = (0..4).map(|k| f(pos[4 * v + k])).collect();
        w.extend([f(0.25), f(0.75)]);
        w.push(h(col[4 * v]) | h(col[4 * v + 1]) << 16);
        w.push(h(col[4 * v + 2]) | h(col[4 * v + 3]) << 16);
        put(&mut o, 0x80_0037_3000 + 32 * v as u64, &w, "vertex buffer")?;
    }
    println!("TOTAL {n} words differ");
    write(&o, Path::new(out))
}

fn write(s: &Snapshot, out: &Path) -> Result<(), String> {
    use smelt_cmd::snap::PARTS;
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let mut c = Vec::new();
    for (name, n) in PARTS {
        let w = &s.parts[name];
        assert_eq!(4 * w.len(), n);
        c.extend(w.iter().flat_map(|x| x.to_le_bytes()));
    }
    std::fs::write(out.join("tri.cmd"), c).map_err(|e| e.to_string())?;
    let mut v = Vec::new();
    for b in &s.bufs {
        v.extend(b.va.to_le_bytes());
        v.extend((4 * b.words.len() as u64).to_le_bytes());
        v.extend(b.flags.to_le_bytes());
        v.extend(b.words.iter().flat_map(|x| x.to_le_bytes()));
    }
    std::fs::write(out.join("tri_va.bin"), v).map_err(|e| e.to_string())
}
