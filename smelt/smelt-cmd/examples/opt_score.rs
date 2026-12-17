//! opt_score FILE.va.ta3d...: `layout_prog_opt` against one-draw vendor captures that use a DrawOpts feature
//! (caller vertex data with several attributes, no literal block, no fragment block, shared block without DOUTU).
//! Operands read from each capture (programs' side, as draws::operands_from); everything else built and compared:
//! VDM stream up to the term pointer, PDS area up to the pass blocks, push/colour/literal blocks, records, tail.
//! Prints per capture `SCORE name right/total features` and each miss.
use smelt_cmd::draws::{decode_pds_data, frag_job, layout_prog_opt, vertex_header, Dma, DrawExt, DrawIn, DrawOpts, DrawProg, FragJob, Pipe, Programs, Rect, Src, GEN, PDS, USC};
use smelt_cmd::snap::Snapshot;
use std::path::Path;

const STREAM: u64 = 0xeb_0000_2000;

fn score(path: &Path) -> Result<(usize, usize, String, Vec<String>), String> {
    let snap = Snapshot::load_va(path)?;
    let rd = |a: u64, n: usize| snap.find(a, n).map(|(i, at)| snap.bufs[i].words[at..at + n].to_vec()).ok_or(format!("{a:#x}+{n} not in capture"));
    let s = rd(STREAM, 40)?;
    let vs_outputs = (2..=16).find(|&n| vertex_header(n) == Some(s[20])).ok_or(format!("vertex header {:08x}", s[20]))?;
    let st = GEN + ((s[18] as u64) << 2);
    let full = rd(st, 23)?;
    let sh_n = ((s[3] >> 1) & 0xff) as usize * 4; // block length from the stream size word
    let (sl, su) = decode_pds_data(&rd(PDS + s[4] as u64, sh_n)?).ok_or("shared block not decoded")?;
    let consts = (st - 0x100) & !0xff; // push block 0x100-aligned, literal blocks (< 0x100) between it and the state
    let fs_n = if s[4] > full[4] { ((s[4] - full[4]) / 4).min(16) as usize } else { 16 };
    let fr = if full[4] != 0 { Some(decode_pds_data(&rd(PDS + full[4] as u64, fs_n)?).ok_or("fragment block not decoded")?) } else { None };
    let mut lits: Vec<(u64, u32)> = fr.iter().flat_map(|f| f.0.iter()).chain(&sl).filter(|x| x.2 >= consts + 0x100 && x.2 < st).map(|x| (x.2, x.1)).collect();
    lits.sort();
    lits.dedup_by_key(|x| x.0);
    if std::env::var("FRAGDUMP").is_ok() {
        // (dst, words, src) per DMA; DOUTU (usc word, hi)
        eprintln!("DUMP {} consts={consts:#x} st={st:#x} frag={:x?} shared={:x?}", path.display(), fr, (&sl, su));
        for &(a, n) in &lits {
            eprintln!("  lit {a:#x} = {:08x?}", rd(a, n as usize)?);
        }
    }
    let src = |a: u64| if a >= consts && a < consts + 0x100 { Src::Push((a - consts) as u32) } else if let Some(i) = lits.iter().position(|x| x.0 == a) { Src::Lit(i) } else { Src::Va(a) };
    let dmas = |l: &[(u32, u32, u64)]| l.iter().map(|&(d, w, a)| Dma { src: src(a), dst: d, words: w }).collect::<Vec<_>>();
    let mut lw = Vec::new();
    for &(a, n) in &lits {
        lw.push(rd(a, n as usize)?);
    }
    let no_literals = st == consts + 0x100;
    let vs_off = s[24];
    let vs_n = ((s[23] >> 1) & 0x1ff) as usize * 4;
    let vs = rd(PDS + vs_off as u64, vs_n)?;
    let usc_vs = vs.iter().rposition(|&w| w >> 16 == 0x9).map(|i| USC + ((vs[i] as u64 & 0xfff_ffff) << 2)).unwrap_or(0);
    let opt = DrawOpts { vs_data: Some((vs, vs_n, s[23] >> 22)), no_literals, no_frag_block: fr.is_none(), shared_no_doutu: su.is_none(), frag_doutu_hi: fr.as_ref().and_then(|f| f.1).map(|u| u.1) };
    let feats = format!("vsz={:08x} lits={} frag={} shDOUTU={}", s[23], !no_literals, fr.is_some(), su.is_some());
    let usc_frag = fr.as_ref().and_then(|f| f.1).map_or(0, |u| USC + ((u.0 as u64) << 2));
    let prog_cap = DrawProg { lits: lw.clone(), frag: fr.as_ref().map_or(vec![], |f| dmas(&f.0)), frag_doutu: fr.as_ref().is_some_and(|f| f.1.is_some()), shared: Some(dmas(&sl)), vs_outputs };
    // FROMPARAMS: the fragment program from its parameters alone (draws::frag_job), not the captured DMA list
    let prog = if std::env::var("FROMPARAMS").is_ok() {
        let fl = &fr.as_ref().ok_or("no fragment block")?.0;
        let litv = match fl.iter().find(|x| x.2 >= consts + 0x100 && x.2 < st) { Some(x) => rd(x.2, x.1 as usize)?, None => vec![] };
        let ub = fl.iter().find(|x| x.2 >> 16 != consts >> 16 && x.2 != 0x80_0002_0c00).ok_or("no uniform DMA")?;
        let shl = sl.iter().find(|x| x.2 >= consts + 0x100).map(|x| rd(x.2, x.1 as usize)).ok_or("no shared literals")??;
        frag_job(&FragJob { lits: litv, ubo: (ub.2 & !0xff, (0..ub.1).map(|i| (ub.2 & 0xff) as u32 + 4 * i).collect()), desc: 0x80_0002_0c00, desc_ao: fl.iter().find(|x| x.2 == 0x80_0002_0c00).ok_or("no descriptor DMA")?.0, shared_lits: shl, vs_outputs, doutu: fr.as_ref().is_some_and(|f| f.1.is_some()) })?
    } else {
        prog_cap
    };
    let lit4: [u32; 4] = if !no_literals && lw.is_empty() { rd(consts + 0x100, 4)?.try_into().unwrap() } else { [0; 4] };
    let pipe = Pipe { sh_code: s[2], vs_code: s[22], usc_vs, usc_sh: su.map_or(0, |u| USC + ((u.0 as u64) << 2)), usc_frag, ed: full[5] & 0xfff, blend: false, fetch: false, literals: lit4 };
    let mut p = Programs::vendor32();
    p.consts = consts;
    p.pds_data = PDS + vs_off as u64;
    let rec = GEN + ((s[30] as u64) << 2);
    if s[29] >> 23 != 1 {
        return Err("indexed draw (2 records): not a DrawOpts case, scored in draws24".into());
    }
    let d = DrawIn { push: rd(consts, 7)?.try_into().unwrap(), colour: rd(consts + 0x20, 4)?.try_into().unwrap(), count: rd(rec, 1)?[0], first: rd(rec + 8, 1)?[0],
        index: None, scissor: None, viewport: None, vertex_offset: 0 };
    // draw 0's scissor rect is stream words 8 and 9 (x | (x + w) << 16, y | (y + h) << 16); pass it when it is not
    // the whole target [a05_sc, a06_scsw: 8x8 in a 32x32 target]
    let rect = |a: u32, b: u32| Rect { x: a & 0xffff, y: b & 0xffff, w: (a >> 16) - (a & 0xffff), h: (b >> 16) - (b & 0xffff) };
    let mut d = d;
    let sc = rect(s[8], s[9]);
    if (sc.x, sc.y, sc.w, sc.h) != (0, 0, p.width, p.height) {
        d.scissor = Some(sc);
    }
    let o = layout_prog_opt(&[d], &[DrawExt { pipe: 0, bindings: vec![], new_push: true }], &[pipe], &p, &[Some(prog)], &[opt]);
    let (mut right, mut total, mut bad) = (0, 0, Vec::new());
    let mut cmp = |what: String, got: &[u32], want: &[u32]| {
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            total += 1;
            if g == w { right += 1 } else { bad.push(format!("{what}+{:#x} got {g:08x} want {w:08x}", 4 * i)) }
        }
    };
    // a05_sc / a06_scsw hold a second draw (stream word 32 = 0x08000000, a new block) after the scissored one: only
    // the first draw's words are this one-draw case; the stream end of a one-draw layout is not compared there
    let two = rd(STREAM + 0x80, 1)?[0] == 0x0800_0000;
    let n = if two { 32 } else { o.stream.len() - 3 };
    cmp("stream".into(), &o.stream[..n], &rd(STREAM, n)?);
    for (a, ws) in &o.objects {
        if *a == o.term {
            continue;
        }
        if *a == p.pds_data {
            let k = ((PDS + o.render_off as u64 - p.pds_data) / 4) as usize;
            cmp("pds".into(), &ws[..k], &rd(*a, k)?);
            continue;
        }
        cmp(format!("{a:#x}"), ws, &rd(*a, ws.len())?);
    }
    if o.state0.1 != full[4] || o.state0.0 != st {
        bad.push(format!("state0 got ({:#x}, {:#x}) want ({st:#x}, {:#x})", o.state0.0, o.state0.1, full[4]));
    }
    Ok((right, total, feats, bad))
}

fn main() {
    for f in std::env::args().skip(1) {
        let name = Path::new(&f).file_name().unwrap().to_string_lossy().into_owned();
        match score(Path::new(&f)) {
            Ok((r, t, feats, bad)) => {
                println!("SCORE {name} {r}/{t} {feats}");
                for b in bad.iter().take(10) {
                    println!("  MISS {b}");
                }
            }
            Err(e) => println!("SKIP {name}: {e}"),
        }
    }
}
