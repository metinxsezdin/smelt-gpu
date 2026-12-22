//! The whole chain `passes::build_with_pass` (single-target build + pass) against batch 19 (fulllog captures of the
//! four M0 pass shapes, 32/64/128): the 3D command, the three PDS data blocks and the end-of-tile program compared
//! word for word. Needs $SMELT_PASS19 = SP/cap19/out (vendor data, never in the repository); skipped otherwise.
//! Inputs taken from the capture (allocator choices): PDS data offsets, the USC word, the constants address, the
//! geometry context. Clear values are not scored (captri's values are input).

use smelt_cmd::fixed::{P_BG_DESC, P_EOT_CODE};
use smelt_cmd::passes::{build_with_pass, AttFormat, Attachment, LoadOp, PassPlaces, EOT_USC_VA};
use smelt_cmd::snap::Snapshot;
use smelt_cmd::{Desc, Format, Target, Tiling};
use std::path::PathBuf;

fn att(format: AttFormat, load: LoadOp, memoryless: bool) -> Attachment {
    Attachment { format, load, store: !memoryless, memoryless, clear: [0; 2] }
}

fn rd(s: &Snapshot, a: u64, n: usize) -> Vec<u32> {
    s.find(a, n).map(|(i, k)| s.bufs[i].words[k..k + n].to_vec()).unwrap_or_default()
}

/// One run: built vs captured words; None when refused. `force` lets unmeasured sizes through (exploration only).
pub fn score_run(dir: &std::path::Path, run: &str, w: u32, h: u32, linear: bool, atts: &[Attachment], force: bool) -> Option<(usize, usize, Vec<String>)> {
    score_rows(dir, run, w, h, linear.then_some(w), atts, force)
}

/// [`score_run`] with a linear target's row length in pixels (None: optimal).
fn score_rows(dir: &std::path::Path, run: &str, w: u32, h: u32, row: Option<u32>, atts: &[Attachment], force: bool) -> Option<(usize, usize, Vec<String>)> {
    let tr = Snapshot::load_capture(dir, run).unwrap_or_else(|e| panic!("{run}: {e}"));
    let t3 = &tr.parts["3D"];
    // pass words only: the target's own words are not scored here, so RGBA16F colour 0 keeps the RGBA8 target (as
    // before) except in the cap30 check, which forces Format::Rgba16f past the readback refusal
    let fmt = match atts[0].format { AttFormat::Bgra8 => Format::Bgra8, AttFormat::Rgba16f if force => Format::Rgba16f, _ => Format::Rgba8 };
    let t = Target { width: w, height: h, tiling: if row.is_some() { Tiling::Linear } else { Tiling::Optimal }, format: fmt };
    let mut d = row.map_or_else(|| Desc::new(t), |r| Desc::with_rows(t, r));
    d.force = force;
    let heap = d.programs.pds_heap;
    let (r, bgo, eo) = (t3[0x54 / 4], t3[0x1d0 / 4], t3[0x1e8 / 4]);
    let rdata = rd(&tr, heap + r as u64, 12);
    let one = atts.len() == 1;
    d.layout.consts = (rdata[4] as u64 | (rdata[5] as u64) << 32) - if one { 0x1c0 } else { 0x1d0 };
    d.layout.ta_ctrl = t3[0x90 / 4] as u64 | (t3[0x94 / 4] as u64) << 32; // allocator choice: input
    let usc_word = rd(&tr, heap + bgo as u64 + 0x20, 1).first().copied().unwrap_or(0);
    let pr_usc = 0xe0_0000_0000 + 4 * rd(&tr, 0xda_0001_d980, 1)[0] as u64; // program placement: input
    let pl = PassPlaces { render_data: r, bg_data: bgo, eot_data: eo, usc_word, pr: Some((pr_usc, 0xda_0001_d980)) };
    let b = match build_with_pass(&d, &tr.parts["ctxG"], 0, atts, &pl, None) {
        Ok(b) => b,
        Err(e) => { println!("REFUSED {run}: {e:?}"); return None; }
    };
    let (mut right, mut total, mut wrong) = (0, 0, Vec::new());
    let mut cmp = |what: &str, got: &[u32], want: &[u32]| {
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            total += 1;
            if g == w { right += 1 } else { wrong.push(format!("{what} +{:#x} got {g:08x} want {w:08x}", 4 * i)) }
        }
        if want.len() < got.len() { wrong.push(format!("{what}: capture too short")) }
    };
    cmp("3D", &b.d3.words, t3);
    let chk_st2 = atts[0].format != AttFormat::Rgba16f || d.target.format == Format::Rgba16f;
    for p in &b.mem {
        let pds = p.va >= heap && p.va < heap + 0x40000 && [r, bgo, eo].contains(&((p.va - heap) as u32));
        let pass_fixed = [heap + P_BG_DESC as u64, heap + P_EOT_CODE as u64].contains(&p.va)
            || (chk_st2 && p.va == d.layout.target_state + 0x40);
        if (pds && !one) || pass_fixed || p.va == EOT_USC_VA || p.va == pr_usc || p.va == 0xda_0001_d980 {
            cmp(p.block.name, &p.block.words, &rd(&tr, p.va, p.block.words.len()));
        }
    }
    Some((right, total, wrong))
}

#[test]
fn pass_chain_against_cap19() {
    let Some(dir) = std::env::var_os("SMELT_PASS19").map(PathBuf::from) else {
        eprintln!("SKIP: set SMELT_PASS19 to SP/cap19/out");
        return;
    };
    use AttFormat::*;
    use LoadOp::*;
    let a = |l| vec![att(Bgra8, l, false), att(Rgba16f, Clear, true)];
    let bsh = |l| vec![att(Bgra8, l, false), att(Rgba16f, Clear, true), att(R32f, Clear, true)];
    let dsh = vec![att(Rgba16f, Clear, false), att(Rgba16f, Clear, true), att(R32f, Clear, true)];
    let csh = vec![att(Rgba16f, Load, false), att(Rgba16f, Clear, true)];
    let runs: Vec<(&str, u32, Vec<Attachment>)> = vec![
        ("single_32", 32, vec![att(Rgba8, Clear, false)]),
        ("single_128", 128, vec![att(Rgba8, Clear, false)]),
        ("A_bgra8_mh_32", 32, a(Clear)), ("A_bgra8_mh_64", 64, a(Clear)), ("A_bgra8_mh_128", 128, a(Clear)),
        ("B_bgra8ld_mh_mr_32", 32, bsh(Load)), ("B_bgra8ld_mh_mr_64", 64, bsh(Load)), ("B_bgra8ld_mh_mr_128", 128, bsh(Load)),
        ("B_clear_32", 32, bsh(Clear)), ("B_premul_32", 32, bsh(Load)),
        ("C_hld_mh_32", 32, csh.clone()), ("C_hld_mh_128", 128, csh),
        ("D_h_mh_mr_32", 32, dsh.clone()), ("D_h_mh_mr_64", 64, dsh.clone()), ("D_h_mh_mr_128", 128, dsh),
        ("B_add_r32_32", 32, { let mut v = bsh(Clear); v[2].store = true; v[2].memoryless = false; v }),
        ("B_add_r32_128", 128, { let mut v = bsh(Clear); v[2].store = true; v[2].memoryless = false; v }),
    ];
    let (mut right, mut total, mut refused) = (0, 0, Vec::new());
    for (run, size, atts) in runs {
        let tr = Snapshot::load_capture(&dir, run).unwrap_or_else(|e| panic!("{run}: {e}"));
        let t3 = &tr.parts["3D"];
        let fmt = if atts[0].format == Bgra8 { Format::Bgra8 } else { Format::Rgba8 };
        let mut d = Desc::new(Target { width: size, height: size, tiling: Tiling::Optimal, format: fmt });
        let heap = d.programs.pds_heap;
        let (r, bgo, eo) = (t3[0x54 / 4], t3[0x1d0 / 4], t3[0x1e8 / 4]);
        let rdata = rd(&tr, heap + r as u64, 12);
        d.layout.consts = (rdata[4] as u64 | (rdata[5] as u64) << 32) - if atts.len() == 1 { 0x1c0 } else { 0x1d0 };
        let usc_word = rd(&tr, heap + bgo as u64 + 0x20, 1).first().copied().unwrap_or(0);
        let pr_usc = 0xe0_0000_0000 + 4 * rd(&tr, 0xda_0001_d980, 1)[0] as u64; // program placement: input
    let pl = PassPlaces { render_data: r, bg_data: bgo, eot_data: eo, usc_word, pr: Some((pr_usc, 0xda_0001_d980)) };
        let b = match build_with_pass(&d, &tr.parts["ctxG"], 0, &atts, &pl, None) {
            Ok(b) => b,
            Err(e) => {
                println!("REFUSED {run}: {e:?}");
                refused.push(run);
                continue;
            }
        };
        let mut wrong = Vec::new();
        let mut cmp = |what: &str, got: &[u32], want: &[u32]| {
            for (i, (g, w)) in got.iter().zip(want).enumerate() {
                total += 1;
                if g == w { right += 1 } else { wrong.push(format!("{what} +{:#x} got {g:08x} want {w:08x}", 4 * i)) }
            }
            if want.len() < got.len() { wrong.push(format!("{what}: capture too short")) }
        };
        cmp("3D", &b.d3.words, t3);
        let chk_st2 = atts[0].format != Rgba16f || d.target.format == Format::Rgba16f;
        for p in &b.mem {
            let pds = p.va >= heap + 0x1f000 && p.va < heap + 0x20000 && [r, bgo, eo].contains(&((p.va - heap) as u32));
            let pass_fixed = [heap + P_BG_DESC as u64, heap + P_EOT_CODE as u64].contains(&p.va)
                || (chk_st2 && p.va == d.layout.target_state + 0x40);
            if pds || pass_fixed || p.va == EOT_USC_VA {
                cmp(p.block.name, &p.block.words, &rd(&tr, p.va, p.block.words.len()));
            }
        }
        println!("{run}: {} wrong", wrong.len());
        for w in &wrong {
            println!("  {w}");
        }
        assert!(wrong.is_empty(), "{run}: {wrong:?}");
    }
    println!("PASS CHAIN cap19: {right} / {total} words right, refused {refused:?}");
}

fn sh(name: &str) -> Vec<Attachment> {
    use AttFormat::*;
    use LoadOp::*;
    match name {
        "single" => vec![att(Rgba8, Clear, false)],
        "A" => vec![att(Bgra8, Clear, false), att(Rgba16f, Clear, true)],
        "B" => vec![att(Bgra8, Load, false), att(Rgba16f, Clear, true), att(R32f, Clear, true)],
        "C" => vec![att(Rgba16f, Load, false), att(Rgba16f, Clear, true)],
        "Dc1" => vec![att(Rgba16f, Clear, false), att(Rgba16f, Clear, false), att(R32f, Clear, true)],
        "Dall" => vec![att(Rgba16f, Clear, false), att(Rgba16f, Clear, false), att(R32f, Clear, false)],
        _ => panic!("{name}"),
    }
}

/// cap21 runs: (name, shape, w, h, linear). Fit runs are in out/, blind ones in blind/ (scored once, see ATTACH-NOTES 13).
pub const CAP21: &[(&str, &str, u32, u32, bool)] = &[
    ("single_lin_32", "single", 32, 32, true), ("single_lin_64", "single", 64, 64, true), ("single_lin_100x36", "single", 100, 36, true),
    ("B_lin_32", "B", 32, 32, true), ("B_lin_64", "B", 64, 64, true), ("B_lin_100x36", "B", 100, 36, true),
    ("A_lin_32", "A", 32, 32, true), ("A_lin_64", "A", 64, 64, true), ("A_lin_100x36", "A", 100, 36, true),
    ("C_lin_32", "C", 32, 32, true), ("C_lin_64", "C", 64, 64, true), ("C_lin_100x36", "C", 100, 36, true),
    ("B_opt_100x36", "B", 100, 36, false), ("A_opt_100x36", "A", 100, 36, false),
    ("D_c1st_32", "Dc1", 32, 32, false), ("D_allst_32", "Dall", 32, 32, false),
    ("single_lin_1080x2410", "single", 1080, 2410, true), ("B_lin_1080x2410", "B", 1080, 2410, true),
    ("A_lin_1080x2410", "A", 1080, 2410, true), ("C_lin_1080x2410", "C", 1080, 2410, true),
    ("single_opt_1080x2410", "single", 1080, 2410, false), ("B_opt_1080x2410", "B", 1080, 2410, false),
];

fn cap21(sub: &str) {
    let Some(dir) = std::env::var_os("SMELT_PASS21").map(PathBuf::from) else {
        eprintln!("SKIP: set SMELT_PASS21 to SP/cap21");
        return;
    };
    let force = std::env::var_os("SMELT_FORCE").is_some();
    let dir = dir.join(sub);
    let (mut r, mut t, mut refused) = (0, 0, Vec::new());
    for &(run, s, w, h, lin) in CAP21 {
        if !dir.join(format!("{run}.log")).is_file() {
            continue;
        }
        match score_run(&dir, run, w, h, lin, &sh(s), force) {
            Some((a, b, wr)) => {
                println!("{sub} {run}: {a} / {b}");
                for x in &wr { println!("  {x}"); }
                r += a;
                t += b;
            }
            None => refused.push(run),
        }
    }
    println!("CAP21 {sub}: {r} / {t} words right, refused {refused:?}");
}

#[test]
fn pass_chain_cap21_fit() {
    cap21("out");
}

/// Run once, after the rules are frozen.
#[test]
#[ignore]
fn pass_chain_cap21_blind() {
    cap21("blind");
}

/// `pass_draws` (layout_ext + pass) placement rules against cap19 one-draw runs: where the pass blocks and the clear
/// values go, compared with the capture's 3D pointers and DMA source. The multi-output fragment PDS block is not in
/// layout_ext, so the check is run with `multi_output_shaders = false` and the known 0x10 shift is reported, not hidden.
#[test]
fn pass_draws_placement_cap19() {
    use smelt_cmd::draws::{DrawExt, DrawIn, DrawProg, Dma, Pipe, Programs, Src};
    use smelt_cmd::passes::pass_draws;
    let Some(dir) = std::env::var_os("SMELT_PASS19").map(PathBuf::from) else { return };
    for (run, s) in [("A_bgra8_mh_32", "A"), ("B_bgra8ld_mh_mr_32", "B"), ("B_clear_32", "B"), ("C_hld_mh_32", "C"), ("B_premul_32", "B")] {
        let tr = Snapshot::load_capture(&dir, run).unwrap();
        let t3 = &tr.parts["3D"];
        let rdata = rd(&tr, 0xda_0000_0000 + t3[0x54 / 4] as u64, 6);
        let clear = rdata[4] as u64 | (rdata[5] as u64) << 32;
        let mut dp = Programs::vendor32();
        dp.consts = clear - 0x1d0; // the constants buffer: the caller's allocation
        let d = DrawIn { push: [0; 7], colour: [0; 4], count: 3, first: 0, index: None, scissor: None, viewport: None, vertex_offset: 0 };
        let e = DrawExt { pipe: 0, bindings: vec![], new_push: true };
        // fragment PDS data as the captures show it (ATTACH-NOTES 15): colour push 4 words to dst 2 plus literals 2 words to
        // dst 8 with DOUTU; B_premul (no push colour) one literal DMA of 4 words to dst 2, no DOUTU
        let lit = dp.consts + 0x100;
        // the draw state: VDM stream word 18 -> state address >> 2 (ptrcheck.py); the fragment literal block is
        // everything from consts + 0x100 up to it, taken from the capture (the shader's constants: compiler input)
        let st_cap = 0x80_0000_0000 + 4 * rd(&tr, 0xeb_0000_2000 + 18 * 4, 1)[0] as u64;
        let lits = vec![rd(&tr, lit, ((st_cap - lit) / 4) as usize)];
        let fd_len = lits[0].len();
        let fd = if run == "B_premul_32" {
            DrawProg { lits, frag: vec![Dma { src: Src::Lit(0), dst: 2, words: 4 }], frag_doutu: false, shared: None, vs_outputs: 4 }
        } else {
            DrawProg { lits, frag: vec![Dma { src: Src::Va(dp.consts + 0x20), dst: 1, words: 4 }, Dma { src: Src::Lit(0), dst: 8, words: 2 }],
                frag_doutu: true, shared: None, vs_outputs: 4 }
        };
        let p = pass_draws(&sh(s), &[d], &[e], &[Pipe::of(&dp)], &dp, 0x924e0, &[Some(fd)]).unwrap();
        println!("{run}: render {:#x} (capture {:#x}), bg {:#x} ({:#x}), eot {:#x} ({:#x}), clear {:#x} ({:#x})",
            p.places.render_data, t3[0x54 / 4], p.places.bg_data, t3[0x1d0 / 4], p.places.eot_data, t3[0x1e8 / 4], p.clear_va, clear);
        println!("{run}: clear {:#x} (capture {clear:#x}) lits {:#x}", p.clear_va, 4 * fd_len);
        println!("{run}: state0 {:#x} (capture {st_cap:#x})", p.draws.state0.0);
        assert_eq!(p.draws.state0.0, st_cap, "{run}: draw state address");
        assert_eq!(p.clear_va, clear, "{run}: clear values address");
        assert_eq!((p.places.render_data, p.places.bg_data, p.places.eot_data), (t3[0x54 / 4], t3[0x1d0 / 4], t3[0x1e8 / 4]), "{run}: PDS offsets");
    }
}

/// `pr_program` against the log captures (cap19, cap21 fit + blind, cap24, cap26 fit): the program 0xda0001d980 names.
/// SPM address words scored apart (rule `pass_spm`).
#[test]
fn pr_program_against_log_captures() {
    use smelt_cmd::passes::{pass_spm, pr_program};
    let Some(sp) = std::env::var_os("SMELT_SP").map(PathBuf::from) else { return };
    let mut runs: Vec<(&str, String, u32, u32, bool, Vec<Attachment>)> = Vec::new();
    for &(r, s, w, h, l) in CAP21 {
        let sub = if sp.join("cap21/blind").join(format!("{r}.log")).is_file() { "cap21/blind" } else { "cap21/out" };
        runs.push((sub, r.to_string(), w, h, l, sh(s)));
    }
    let c19 = [("single_32", "single", 32), ("single_128", "single", 128), ("A_bgra8_mh_32", "A", 32), ("A_bgra8_mh_64", "A", 64), ("A_bgra8_mh_128", "A", 128),
        ("B_bgra8ld_mh_mr_32", "B", 32), ("B_bgra8ld_mh_mr_64", "B", 64), ("B_bgra8ld_mh_mr_128", "B", 128), ("C_hld_mh_32", "C", 32), ("C_hld_mh_128", "C", 128)];
    for (r, s, n) in c19 { runs.push(("cap19/out", r.to_string(), n, n, false, sh(s))); }
    let dsh = vec![att(AttFormat::Rgba16f, LoadOp::Clear, false), att(AttFormat::Rgba16f, LoadOp::Clear, true), att(AttFormat::R32f, LoadOp::Clear, true)];
    for n in [32, 64, 128] { runs.push(("cap19/out", format!("D_h_mh_mr_{n}"), n, n, false, dsh.clone())); }
    for r in ["k1_log_copy", "k3_log_nocopy"] { runs.push(("cap24/out", r.to_string(), 32, 32, false, sh("Dall"))); }
    for (r, w, h) in [("B_d2_p1_32", 32, 32), ("B_d2_p2_32", 32, 32), ("B_d3_p3_32", 32, 32), ("B_d8_p2_32", 32, 32), ("B_d6_p3_64", 64, 64), ("B_d4_p2_780x1740", 780, 1740)] {
        runs.push(("cap26/out", r.to_string(), w, h, false, sh("B")));
    }
    let (mut right, mut wrong, mut refused, mut spm_ok, mut spm_bad) = (0, 0, 0, 0, Vec::new());
    for (sub, r, w, h, lin, atts) in runs {
        let dir = sp.join(sub);
        if !dir.join(format!("{r}.log")).is_file() { continue; }
        let s = Snapshot::load_capture(&dir, &r).unwrap();
        let d = rd(&s, 0xda_0001_d980, 1)[0];
        let mut got = rd(&s, 0xe0_0000_0000 + 4 * d as u64, 40);
        if let Some(e) = got.iter().position(|&x| x == 0x8000_031c) { got.truncate(e + 1); }
        match pr_program(&atts, w, h, pass_spm(&atts, w, h, lin)) {
            Ok(b) => {
                let sp_at: Vec<usize> = if b.words[0] == 0x25c { vec![4, 5, 19, 20] } else { vec![2, 3] };
                let same = b.words.len() == got.len();
                let rest = same && (0..got.len()).all(|i| sp_at.contains(&i) || b.words[i] == got[i]);
                if rest { right += 1 } else { wrong += 1; println!("PR {sub} {r}: built {:08x?}\n   capture {:08x?}", b.words, got); }
                if same && sp_at.iter().all(|&i| b.words[i] == got[i]) { spm_ok += 1 } else { spm_bad.push(r.clone()) }
            }
            Err(e) => { refused += 1; println!("PR {sub} {r}: {e}"); }
        }
    }
    println!("PR program log: {right} right, {wrong} wrong, {refused} refused; SPM address rule {spm_ok} right, wrong in {spm_bad:?}");
}

/// cap26 (shape B, several draws and pipelines): the pass words, PDS pass blocks, end-of-tile and partial-render
/// programs with `score_run`; fit in out/, blind in blind/ (scored once with cee298d).
fn cap26(sub: &str) {
    let Some(sp) = std::env::var_os("SMELT_SP").map(PathBuf::from) else { return };
    let dir = sp.join("cap26").join(sub);
    let (mut r, mut t) = (0, 0);
    for (run, w, h) in [("B_d2_p1_32", 32, 32), ("B_d2_p2_32", 32, 32), ("B_d3_p3_32", 32, 32), ("B_d8_p2_32", 32, 32), ("B_d6_p3_64", 64, 64),
        ("B_d4_p2_780x1740", 780, 1740), ("B_d5_p3_32", 32, 32), ("B_d16_p2_128", 128, 128), ("B_d3_p2_100x36", 100, 36), ("B_d12_p3_780x1740", 780, 1740)] {
        if !dir.join(format!("{run}.log")).is_file() { continue; }
        if let Some((a, b, wr)) = score_run(&dir, run, w, h, false, &sh("B"), false) {
            println!("cap26 {sub} {run}: {a} / {b}");
            for x in &wr { println!("  {x}"); }
            r += a;
            t += b;
        }
    }
    println!("CAP26 {sub}: {r} / {t}");
}

#[test]
fn pass_chain_cap26_fit() {
    cap26("out");
}

#[test]
#[ignore]
fn pass_chain_cap26_blind() {
    cap26("blind");
}

/// cap30 (RGBA16F 32x32, log mode, optimal + linear): pass words scored against plan.txt's prediction (pass_job with
/// [Rgba16f Clear]); forced past the readback refusal (the copy command is what cap30 measures). Env SMELT_SP.
#[test]
fn cap30_rgba16f_pass_words() {
    let Some(sp) = std::env::var_os("SMELT_SP").map(PathBuf::from) else { return };
    let dir = sp.join("cap30/out");
    let clr = smelt_cmd::passes::half_clear_words([0.1, 0.5, 2.5, -1.0]);
    let att = Attachment { format: AttFormat::Rgba16f, load: LoadOp::Clear, store: true, memoryless: false, clear: clr };
    for (run, lin) in [("t1_opt", false), ("t2_lin", true)] {
        let r = score_run(&dir, run, 32, 32, lin, &[att], true);
        match r {
            Some((right, total, wrong)) => println!("cap30 {run}: {right}/{total} {wrong:?}"),
            None => println!("cap30 {run}: refused"),
        }
    }
}

/// `ios_pass` at other sizes: its partial-render program (the one size-dependent block) against the captured program of
/// shape B (same formats as iOS: BGRA8 + memoryless RGBA16F + R32F) at every captured size, optimal and linear.
#[test]
fn ios_pass_sizes_against_captures() {
    use smelt_cmd::passes::{ios_pass, IosInputs, IosPlaces};
    let Some(sp) = std::env::var_os("SMELT_SP").map(PathBuf::from) else { return };
    let pl = IosPlaces::rawtex_pm4();
    let inp = IosInputs { clear_prog: [0; 12], bg2_prog: [0; 18], dout_u_prog: [0; 7] };
    let mut n = 0;
    for (sub, r, w, h, l) in [("cap19/out", "B_bgra8ld_mh_mr_32", 32, 32, false), ("cap19/out", "B_bgra8ld_mh_mr_64", 64, 64, false),
        ("cap19/out", "B_bgra8ld_mh_mr_128", 128, 128, false), ("cap21/out", "B_opt_100x36", 100, 36, false),
        ("cap26/out", "B_d4_p2_780x1740", 780, 1740, false), ("cap21/out", "B_opt_1080x2410", 1080, 2410, false),
        ("cap21/out", "B_lin_32", 32, 32, true), ("cap21/out", "B_lin_64", 64, 64, true), ("cap21/out", "B_lin_100x36", 100, 36, true),
        ("cap21/out", "B_lin_1080x2410", 1080, 2410, true)] {
        let dir = sp.join(sub);
        if !dir.join(format!("{r}.log")).is_file() { continue; }
        let s = Snapshot::load_capture(&dir, r).unwrap();
        let d = rd(&s, 0xda_0001_d980, 1)[0];
        let out = ios_pass(w, h, l, None, 0, &[], &pl, &inp).unwrap_or_else(|e| panic!("{r}: {e}"));
        let pr = &out.iter().find(|b| b.name == "partial-render store program").unwrap().words;
        assert_eq!(&rd(&s, 0xe0_0000_0000 + 4 * d as u64, pr.len()), pr, "{r}");
        n += 1;
    }
    eprintln!("ios_pass sizes: {n} captures word for word");
}

/// capshare1: iOS's 3 attachments with colour 0 in plain rows, CLEAR and LOAD, 780x1740 among the sizes, without forcing anything.
#[test]
fn pass_chain_capshare1() {
    let Some(dir) = std::env::var_os("SMELT_SP").map(|s| PathBuf::from(s).join("capshare1/out")).filter(|d| d.is_dir()) else { return };
    let mut clear = sh("B");
    clear[0].load = LoadOp::Clear;
    for (run, w, h, a) in [("p3_clr_64x64", 64, 64, &clear), ("p3_clr_100x36", 100, 36, &clear), ("p3_clr_780x1740", 780, 1740, &clear), ("p3_ld_780x1740", 780, 1740, &sh("B"))] {
        let (right, total, wrong) = score_run(&dir, run, w, h, true, a, false).unwrap_or_else(|| panic!("{run} refused"));
        println!("capshare1 {run}: {right} / {total}");
        assert!(wrong.is_empty() && total > 170, "{run}: {wrong:?}");
    }
}

/// The same with colour 0 in rows longer than its width, 3 sizes, CLEAR and LOAD (capshare1, capshare2): an AHardwareBuffer's rows.
#[test]
fn pass_chain_in_longer_rows() {
    let Some(sp) = std::env::var_os("SMELT_SP").map(PathBuf::from).filter(|d| d.join("capshare2/out").is_dir()) else { return println!("SKIP: no capshare2") };
    let mut clear = sh("B");
    clear[0].load = LoadOp::Clear;
    for (dir, size, w, h, row) in [("capshare2/out", "100x36", 100, 36, 128), ("capshare2/out", "300x300", 300, 300, 320), ("capshare1/out", "780x1740", 780, 1740, 800)] {
        for (run, a) in [(format!("ap3_clr_{size}"), &clear), (format!("ap3_ld_{size}"), &sh("B"))] {
            let (right, total, wrong) = score_rows(&sp.join(dir), &run, w, h, Some(row), a, false).unwrap_or_else(|| panic!("{run} refused"));
            println!("{run}: {right} / {total}");
            assert!(wrong.is_empty() && total > 170, "{run}: {wrong:?}");
        }
    }
}
