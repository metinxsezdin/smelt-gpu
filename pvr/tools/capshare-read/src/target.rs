//! Colour targets in rows: the words smelt-cmd builds against a capture's.
//!
//! Addresses are taken from the capture (an imported buffer does not lie where the vendor's own image does); every word that is computed
//! from an address elsewhere is then a real check.

use crate::cap::{Cap, Job};
use smelt_cmd::passes::{self, AttFormat, Attachment, LoadOp, PassPlaces};
use smelt_cmd::snap::Snapshot;
use smelt_cmd::{build, Desc, Format, Layout, Target, Tiling};

const PDS: u64 = 0xda_0000_0000;
const USC: u64 = 0xe0_0000_0000;

/// A word that is not as built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diff {
    pub at: String,
    pub built: u32,
    pub captured: u32,
}

/// The result for one capture. `refused`: smelt-cmd builds no such target; the words compared are then this tool's candidate.
#[derive(Default)]
pub struct Cmp {
    pub refused: Option<String>,
    pub words: usize,
    /// Wrong whatever the row length is taken for.
    pub wrong: Vec<Diff>,
    /// Built from the row length instead of the width these are right (only with rows longer than the width).
    pub follow_row: Vec<Diff>,
    /// Addresses that are not the vendor's usual ones for this size.
    pub moved: Vec<String>,
    /// Built blocks the capture has no words for: nothing is known about them.
    pub absent: Vec<String>,
}

fn desc(w: u32, h: u32, f: Format) -> Desc {
    let mut d = Desc::new(Target { width: w, height: h, tiling: Tiling::Linear, format: f });
    d.force = true;
    d
}

/// The attachments of a captri job (clear values: captri's own, so input).
pub fn attachments(j: &Job) -> Vec<Attachment> {
    let n = j.num("natt").unwrap_or(1) as usize;
    let extra: Vec<&str> = j.str("attfmts").split(',').collect();
    let bit = |k: &str, i: usize| j.num(k).unwrap_or(0) >> i & 1 == 1;
    (0..n)
        .map(|i| {
            let format = match if i == 0 { j.format() } else { extra.get(i - 1).copied().unwrap_or("rgba8") } {
                "bgra8" => AttFormat::Bgra8,
                "rgba16f" => AttFormat::Rgba16f,
                "r32f" => AttFormat::R32f,
                "bgra8srgb" => AttFormat::Bgra8Srgb,
                _ => AttFormat::Rgba8,
            };
            let load = if bit("ldmask", i) { LoadOp::Load } else if bit("dcmask", i) { LoadOp::DontCare } else { LoadOp::Clear };
            let memoryless = bit("trmask", i);
            Attachment { format, load, store: !memoryless && !bit("stmask", i), memoryless, clear: [0; 2] }
        })
        .collect()
}

/// `vendor`'s layout with the addresses this capture uses. None when a pointer cannot be read.
fn layout(c: &Cap, vendor: Layout, clear_off: u64) -> Option<Layout> {
    let pair = |w: &[u32]| w.first().zip(w.get(1)).map(|(a, b)| *a as u64 | ((*b & 0xff) as u64) << 32);
    let mut l = vendor;
    let d3 = c.part("3D");
    l.image = pair(c.words(l.target_state + 8, 2))?;
    l.spm = pair(c.words(l.spm_state + 8, 2))?;
    l.vertex = l.spm + (vendor.vertex - vendor.spm);
    l.consts = pair(c.words(PDS + *d3.get(0x54 / 4)? as u64 + 0x10, 2))? - clear_off;
    l.ta_ctrl = pair(d3.get(0x90 / 4..)?)?;
    if let Some(s) = c.part("TDM").get(0x18 / 4..).and_then(pair) {
        l.tdm_stream = s - 0x80;
        l.readback = pair(c.words(l.tdm_stream + 0x9c, 2)).unwrap_or(l.readback);
    }
    if l.ta_buf_size != 0 {
        l.ta_buf = l.ta_ctrl;
    }
    Some(l)
}

fn moved(l: &Layout, v: &Layout) -> Vec<String> {
    [("image", l.image, v.image), ("SPM buffer", l.spm, v.spm), ("readback", l.readback, v.readback), ("constants", l.consts, v.consts),
        ("copy stream", l.tdm_stream, v.tdm_stream), ("ta control", l.ta_ctrl, v.ta_ctrl)]
        .iter()
        .filter(|(_, a, b)| a != b)
        .map(|(n, a, b)| format!("{n} {a:#x}, usual {b:#x}"))
        .collect()
}

#[derive(Default)]
struct Tally {
    n: usize,
    d: Vec<Diff>,
    absent: Vec<String>,
}

impl Tally {
    fn block(&mut self, what: &str, base: u64, built: &[u32], captured: &[u32]) {
        if captured.len() < built.len() {
            self.absent.push(format!("{what} {base:#x}"));
            return;
        }
        self.n += built.len();
        for (i, (&b, &c)) in built.iter().zip(captured).enumerate().filter(|(_, (b, c))| b != c) {
            self.d.push(Diff { at: format!("{what} {:#x}", base + 4 * i as u64), built: b, captured: c });
        }
    }
}

/// One RGBA8 / BGRA8 attachment: the whole input as smelt-cmd's own tests prepare it from the 32x32 base, every word of the five
/// commands and of all buffers both have. `w`: the width to build for.
fn single(c: &Cap, base: &Snapshot, w: u32, f: Format) -> Result<(Tally, Layout, Layout), String> {
    let (_, h) = c.job.size();
    let mut d = desc(w, h, f);
    if let Some(k) = c.job.num("colour") {
        d.draws[0].colour = k;
    }
    let vendor = d.layout;
    d.layout = layout(c, vendor, 0x1c0).ok_or("a pointer of the target is not in the capture")?;
    let mut s = base.clone();
    s.relocate(&Layout::vendor(&Target::new(32, 32)), &d.layout);
    let b = build(&d, &base.parts["ctxG"], 0).map_err(|e| e.to_string())?;
    s.apply(&b)?;
    let mut t = Tally::default();
    for (name, _) in smelt_cmd::snap::PARTS {
        let mut built = s.parts[name].clone();
        let got = c.part(name);
        if name == "TA" && got.len() > 0x28 {
            built[0xa0 / 4] = got[0xa0 / 4]; // this run's sync address
        }
        t.block(name, 0, &built, got);
    }
    for g in &s.bufs {
        if let Some(k) = c.snap.bufs.iter().find(|k| k.va == g.va && k.words.len() == g.words.len()) {
            t.block("buffer", g.va, &g.words, &k.words);
        }
    }
    // Every built block must have been among them; one whose buffer has another size is compared by itself.
    let whole = |va: u64| {
        let same = |g: &smelt_cmd::snap::Buf| c.snap.bufs.iter().any(|k| k.va == g.va && k.words.len() == g.words.len());
        s.bufs.iter().any(|g| va >= g.va && va < g.va + 4 * g.words.len() as u64 && same(g))
    };
    for p in b.mem.iter().filter(|p| !whole(p.va)) {
        t.block(p.block.name, p.va, &p.block.words, c.words(p.va, p.block.words.len()));
    }
    for p in b.bits.iter().filter(|p| !whole(p.va)) {
        t.block(p.src.name, p.va, &[p.value], c.words(p.va, 1));
    }
    Ok((t, d.layout, vendor))
}

/// Any other pass: the 3D command, the pass's blocks (PDS data, end-of-tile and partial-render programs, LOAD state), as
/// smelt-cmd/tests/pass_chain.rs compares them, and the target's and SPM buffer's image states.
fn pass(c: &Cap, w: u32) -> Result<(Tally, Layout, Layout), String> {
    let (_, h) = c.job.size();
    let atts = attachments(&c.job);
    // smelt-cmd's target knows neither sRGB nor RGBA16F at other sizes than 32x32: the nearest 8-bit one, and the format's words below.
    let f = if matches!(c.job.format(), "bgra8" | "bgra8srgb") { Format::Bgra8 } else { Format::Rgba8 };
    let mut d = desc(w, h, f);
    let mut vendor = d.layout;
    vendor.spm = passes::pass_spm(&atts, w, h, true);
    if atts[0].format == AttFormat::Bgra8Srgb {
        vendor.spm = vendor.image + (w as u64 * h as u64 * 4).next_multiple_of(4096); // pass_spm counts 8 bytes a pixel
    }
    let one = atts.len() == 1;
    let l = layout(c, vendor, if one { 0x1c0 } else { 0x1d0 }).ok_or("a pointer of the target is not in the capture")?;
    d.layout = l;
    if one {
        d.layout.consts -= 0x10; // build_with_pass puts the clear values at + 0x1d0; one attachment has them at + 0x1c0
    }
    let d3 = c.part("3D");
    let (rd, bg, ed) = (d3[0x54 / 4], d3[0x1d0 / 4], d3[0x1e8 / 4]);
    let usc_word = c.words(PDS + bg as u64 + 0x20, 1).first().copied().unwrap_or(0);
    let pr = c.words(0xda_0001_d980, 1).first().map(|p| USC + 4 * *p as u64);
    let pl = PassPlaces { render_data: rd, bg_data: bg, eot_data: ed, usc_word, pr: None };
    let b = passes::build_with_pass(&d, c.part("ctxG"), 0, &atts, &pl, None).map_err(|e| e.to_string())?;
    // The two image states. The low bits per format are 32x32 captures' (cap30 t2_lin, capfmt81); the sizes and rows are the usual fields.
    let mut st = smelt_cmd::build::target_state(&d).words;
    let mut spm = [((w - 1) & 31) << 27 | 0x000c_0b61, (w - 1) >> 5 | (h - 1) << 10, l.spm as u32, 0x4000_0000 | (l.spm >> 32) as u32, 0x100];
    if atts[0].format.words() == 2 {
        spm[0] = ((w - 1) & 31) << 27 | 0x0011_8361;
        spm[4] = 0x200;
    }
    match atts[0].format {
        AttFormat::Rgba16f => {
            st[0] = ((w - 1) & 31) << 27 | 0x000e_029c;
            st[4] = 0;
        }
        AttFormat::Bgra8Srgb => st[4] = passes::SRGB_IMAGE_STATE_10,
        _ => {}
    }
    let mut t = Tally::default();
    t.block("3D", 0, &b.d3.words, d3);
    let fixed = [PDS + smelt_cmd::fixed::P_BG_DESC as u64, PDS + smelt_cmd::fixed::P_EOT_CODE as u64, passes::EOT_USC_VA];
    for p in &b.mem {
        let pds = [rd, bg, ed].iter().any(|o| p.va == PDS + *o as u64);
        if pds || fixed.contains(&p.va) || (p.va == l.target_state + 0x40 && atts[0].load == LoadOp::Load) {
            let mut words = p.block.words.clone();
            if p.va == passes::EOT_USC_VA && words[0] & 0xffff == 0x019c {
                // eot_program names the vendor's usual image address; here the captured one.
                words[..2].copy_from_slice(&smelt_cmd::size::usc_addr_words(l.image));
            }
            if p.va == l.target_state + 0x40 {
                words[..8].copy_from_slice(&st); // a LOAD reads the target through a copy of its state
            }
            t.block(p.block.name, p.va, &words, c.words(p.va, words.len()));
        }
    }
    if let Some(va) = pr {
        let p = passes::pr_program(&atts, w, h, l.spm).map_err(|e| e.to_string())?;
        t.block("partial-render store program", va, &p.words, c.words(va, p.words.len()));
    }
    t.block("target image state", l.target_state, &st, c.words(l.target_state, st.len()));
    if atts.len() == 1 {
        t.block("SPM image state", l.spm_state, &spm, c.words(l.spm_state, spm.len()));
    }
    Ok((t, l, vendor))
}

/// Compares colour 0 of a capture. `base`: the 32x32 input of smelt-cmd's tests ($PVRSP/sz32).
pub fn compare(c: &Cap, base: &Snapshot) -> Result<Cmp, String> {
    let (w, h) = c.job.size();
    let atts = attachments(&c.job);
    let eight = matches!(atts[0].format, AttFormat::Rgba8 | AttFormat::Bgra8);
    let one = |w: u32| {
        if eight && atts.len() == 1 && atts[0].load == LoadOp::Clear {
            single(c, base, w, if atts[0].format == AttFormat::Bgra8 { Format::Bgra8 } else { Format::Rgba8 })
        } else {
            pass(c, w)
        }
    };
    let (t, l, v) = one(w)?;
    let mut out = Cmp { words: t.n, moved: moved(&l, &v), absent: t.absent, ..Cmp::default() };
    if atts.len() > 1 {
        out.moved.truncate(2); // what lies behind the memoryless images is not predicted here
        out.moved.retain(|m| m.starts_with("image") || m.starts_with("SPM"));
    }
    let bpp = if atts[0].format == AttFormat::Rgba16f { 8 } else { 4 };
    let row = c.target_row.map_or(w, |r| r / bpp);
    let at_row = if row != w { Some(one(row)?.0) } else { None };
    for d in t.d {
        // Right when built for the row length: neither built width gives a second wrong word at that place.
        match &at_row {
            Some(r) if !r.d.iter().any(|x| x.at == d.at) => out.follow_row.push(d),
            _ => out.wrong.push(d),
        }
    }
    out.refused = refusal(&atts, w, h, row);
    Ok(out)
}

/// What smelt-cmd says to this target when nothing is forced.
fn refusal(atts: &[Attachment], w: u32, h: u32, row: u32) -> Option<String> {
    let f = match atts[0].format {
        AttFormat::Bgra8 => Format::Bgra8,
        AttFormat::Rgba8 => Format::Rgba8,
        AttFormat::Rgba16f => Format::Rgba16f,
        _ => return Some("no such colour 0 in desc::Format".into()),
    };
    let mut d = desc(w, h, f);
    d.force = false;
    if let Err(e) = d.check() {
        return Some(e.to_string());
    }
    if atts.len() > 1 && !passes::pass_size_ok(&d) {
        return Some(format!("{w}x{h} linear is not in passes::PASS_SIZES"));
    }
    (row != w).then(|| "desc::Target has no row length of its own (rows = width)".into())
}
