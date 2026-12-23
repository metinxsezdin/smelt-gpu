//! Smelt's own present pass (INTEGRATION-NOTES 3d), first form: a replay of the vendor's k03L job (linear RGBA8
//! target, one oversized triangle from `gl_VertexIndex` with uv = (pos + 1) / 2, one texture, nearest, clamp) with
//! the guest's picture as the texture. For 1:1 this is the host's present: every pixel centre samples the texel
//! centre of the same pixel, v = 0 at the top.
//!
//! Base: rawtex inputs from a capture of that job at the target size (`pvr/tools/mkk03.py`: k03L for 32x32, p2 for
//! 780x1740; vendor data, read at run time from the scratchpad, never in the repository).
//!
//! What we change on purpose (everything else is the capture, word for word; `prepare` lists each):
//! - the texture: the vendor's record right after the target becomes our wrapped host memory at the same address
//!   (no record-size limit, as the target), filled with the guest's picture;
//! - the image entry in the texture-state heap: `texstate::guest_linear_image` for our size and pitch (the vendor's
//!   entry for its 4x4 texture is rebuilt by the same function first, as a check);
//! - texture-state pages go to `TextureStateHeap` (they are not mapped as buffers);
//! - GPU-only buffers: rawtri's list for the size (the vendor's own ones for this job, as rawtex), without rawtri's
//!   vertex, readback and image-state buffers, which the capture holds itself;
//! - records the GPU job does not read (captri's copy destination) are dropped when larger than 1 MiB, after a check
//!   that no command or buffer word holds their address;
//! - TA +0xa0 (the sync prim, at run time, as rawtri).
//! Checked, unchanged: the fragment program equals `pvrtex::program` (plain varying form) and the sampler entry
//! equals `texstate::sampler` (nearest, clamp).

use crate::pvrexec::Replay;
use smelt_cmd::snap::{Buf, Snapshot};
use smelt_cmd::texstate::{self, Format, Sampler};
use smelt_cmd::{Desc, Draw, Target, Tiling};
use smelt_shaderc::sample::{Coord, Form, Use};
use std::path::Path;

const TS_BASE: u64 = 0xf0_0001_0000;
const TS_SIZE: u64 = 0x4000_0000;
const IMAGE_ENTRY: u64 = TS_BASE + 0x20;
const SAMPLER_ENTRY: u64 = 0xf0_4000_ffe0;
const SPILL: (u64, u64) = (0x80_0012_3000, 0x24_0000);
const BIT63: u64 = 1 << 63;
const MAX_RECORD: usize = 0x10_0000;

fn page(n: u64) -> u64 {
    (n + 0xfff) & !0xfff
}

/// A prepared present: the description, the snapshot to submit, the replay parts, our texture's place.
pub struct Prepared {
    pub desc: Desc,
    pub snap: Snapshot,
    pub replay: Replay,
    /// GPU address and size of our wrapped texture (the caller's memfd holds `w * h * 4` bytes of picture).
    pub tex_va: u64,
    pub tex_size: u64,
    /// Every change from the capture, in words.
    pub changes: Vec<String>,
    /// Checks that passed (program, sampler, vendor image entry, overlaps, records).
    pub checks: Vec<String>,
}

/// The plain one-texture form k03L draws with.
pub fn form() -> Form {
    Form { coord: Coord::Varying, lod: smelt_shaderc::sample::Lod::None, use_: Use::Output, textures: 1, offset: (0, 0), binding: 0 }
}

pub fn sampler_nearest_clamp() -> Sampler {
    Sampler { aniso: 1, border: 4, u: 2, v: 2, w: 2, ..Default::default() }
}

fn word_at(snap: &Snapshot, va: u64) -> Option<u32> {
    snap.find(va, 1).map(|(i, k)| snap.bufs[i].words[k])
}

/// Builds the present of a `w` x `h` RGBA8 picture into a linear `w` x `h` RGBA8 target from the capture in `base`.
pub fn prepare(base: &Path, w: u32, h: u32) -> Result<Prepared, String> {
    prepare_with(base, None, w, h)
}

/// The driver's own CPU-visible buffers a fulllog capture does not dump (unmapped at both dumps) but rawtri's
/// vadump input holds (sz32): PDS page 0, USC page 0, 0x8000000000.., the driver's image-entry buffer, ctxF +8.
pub const DRIVER_BUFS: [u64; 7] = [0x80_0000_0000, 0x80_0002_1000, 0x80_0002_2000, 0x80_0012_0000, 0xda_0000_0000, 0xe0_0000_0000, 0xf0_0000_0000];

/// As `prepare`; `fill`: a rawtri input (tri_va.bin, e.g. sz32) whose DRIVER_BUFS records are added where the
/// capture lacks them.
pub fn prepare_with(base: &Path, fill: Option<&Path>, w: u32, h: u32) -> Result<Prepared, String> {
    let mut snap = Snapshot::load_tri(base)?;
    let mut filled = Vec::new();
    if let Some(f) = fill {
        let src = Snapshot::load_tri(f)?;
        for va in DRIVER_BUFS {
            if snap.bufs.iter().any(|b| b.va == va) { continue; }
            let b = src.bufs.iter().find(|b| b.va == va).ok_or(format!("{}: no record at {va:#x}", f.display()))?;
            filled.push(format!("driver buffer {va:#x} ({:#x} bytes, flags {:#x}, {} non-zero words) from {}", 4 * b.words.len(), b.flags,
                b.words.iter().filter(|x| **x != 0).count(), f.display()));
            snap.bufs.push(b.clone());
        }
        snap.bufs.sort_by_key(|b| b.va);
    }
    let target = Target { width: w, height: h, tiling: Tiling::Linear, format: smelt_cmd::Format::Rgba8 };
    let mut d = Desc::new(target);
    d.draws = vec![Draw::triangles(1, Draw::BASE_CORNERS, 0)];
    d.check().map_err(|e| e.to_string())?;
    let (mut changes, mut checks) = (filled, Vec::new());
    let l = d.layout.clone();

    // The capture must be of this size: TA +0x84 as smelt-cmd builds it.
    let ta = snap.parts.get("TA").cloned().ok_or("tri.cmd without TA")?;
    let want84 = smelt_cmd::build::ta(&d, 0).bytes();
    let want84 = u32::from_le_bytes(want84[0x84..0x88].try_into().unwrap());
    if ta.get(0x84 / 4) != Some(&want84) {
        return Err(format!("{}: TA +0x84 {:#x?}, a {w}x{h} capture has {want84:#x}", base.display(), ta.get(0x84 / 4)));
    }
    checks.push(format!("TA +0x84 = {want84:#010x}: the capture is {w}x{h}"));

    // Checked, unchanged: program and sampler.
    let (prog, _) = crate::pvrtex::program(&form())?;
    let found = snap.bufs.iter().find_map(|b| b.words.windows(prog.len()).position(|x| x == prog.as_slice()).map(|k| b.va + 4 * k as u64));
    let pva = found.ok_or("pvrtex::program not found in the capture's USC code")?;
    checks.push(format!("fragment program = pvrtex::program at {pva:#x}"));
    let smp = texstate::sampler(&sampler_nearest_clamp())?;
    let got: Vec<u32> = (0..4).map(|k| word_at(&snap, SAMPLER_ENTRY + 4 * k).unwrap_or(0xdead)).collect();
    if got != smp {
        return Err(format!("sampler entry {SAMPLER_ENTRY:#x} = {got:08x?}, texstate gives {smp:08x?}"));
    }
    checks.push(format!("sampler entry {SAMPLER_ENTRY:#x} = texstate::sampler(nearest, clamp)"));

    // The vendor's texture: the record right after the target; its image entry rebuilt by texstate.
    let vtex = l.image + l.image_size;
    let vtex_vendor = vtex;
    let vi = snap.bufs.iter().position(|b| b.va == vtex).ok_or(format!("no texture record at {vtex:#x} after the target"))?;
    let ventry: Vec<u32> = (0..8).map(|k| word_at(&snap, IMAGE_ENTRY + 4 * k).unwrap_or(0xdead)).collect();
    let vsize = 4 * snap.bufs[vi].words.len() as u64;
    let rebuilt = texstate::guest_linear_image(vtex, vsize, 0, 4, 4, Format::Rgba8, "rgba", 16, 1)?;
    if ventry != rebuilt {
        return Err(format!("vendor image entry {ventry:08x?} != texstate::guest_linear_image(4x4) {rebuilt:08x?}"));
    }
    checks.push(format!("vendor image entry {IMAGE_ENTRY:#x} = texstate::guest_linear_image({vtex:#x}, 4x4, pitch 16)"));

    // Our texture: wrapped host memory at the start of the guest window, clear of the vendor's buffers and of the
    // partial-render (SPM) range the 3D command names right after the vendor's texture.
    let tex_size = page(w as u64 * h as u64 * 4);
    let tva = smelt_kmd::import::GUEST_WINDOW.0;
    snap.bufs.remove(vi);
    changes.push(format!("texture: vendor 4x4 record {vtex:#x} ({vsize:#x} bytes) dropped; ours is wrapped host memory {tva:#x}+{tex_size:#x} ({w}x{h} picture)"));
    let vtex = tva;
    let entry = texstate::guest_linear_image(vtex, tex_size, 0, w, h, Format::Rgba8, "rgba", w * 4, 1)?;
    for (k, (a, b)) in ventry.iter().zip(entry.iter()).enumerate() {
        if a != b {
            changes.push(format!("image entry {:#x}: {a:08x} -> {b:08x}", IMAGE_ENTRY + 4 * k as u64));
        }
    }

    // Texture-state pages to the heap; other 6.33 pages become ordinary buffers (flags 0x333, as rawtex).
    let mut tex_state = Vec::new();
    let mut bufs = Vec::new();
    for mut b in std::mem::take(&mut snap.bufs) {
        if b.flags & BIT63 != 0 && b.va >= TS_BASE && b.va < TS_BASE + TS_SIZE {
            let mut words = b.words.clone();
            if b.va == TS_BASE {
                words[8..16].copy_from_slice(&entry);
            }
            tex_state.push((b.va, words));
            changes.push(format!("texture-state page {:#x} -> TextureStateHeap (not a buffer)", b.va));
            continue;
        }
        if b.flags & BIT63 != 0 {
            b.flags = 0x333;
            changes.push(format!("{:#x}: 6.33 page of the vendor -> buffer with flags 0x333 (as rawtex)", b.va));
        }
        bufs.push(b);
    }
    snap.bufs = bufs;

    // Records over 1 MiB: dropped when no word refers to them.
    let mut keep = Vec::new();
    for b in std::mem::take(&mut snap.bufs) {
        if b.words.len() * 4 > MAX_RECORD {
            let (lo, hi) = (b.va as u32, (b.va >> 32) as u32);
            let refd = snap.parts.values().chain(keep.iter().map(|x: &Buf| &x.words)).chain(tex_state.iter().map(|x| &x.1))
                .any(|w| w.windows(2).any(|p| p[0] & !0xfff == lo & !0xfff && p[1] & 0xff == hi));
            if refd {
                return Err(format!("record {:#x} ({:#x} bytes) is over 1 MiB and referenced", b.va, b.words.len() * 4));
            }
            changes.push(format!("record {:#x} ({:#x} bytes, deadbeef, not referenced by any word) dropped", b.va, b.words.len() * 4));
            continue;
        }
        keep.push(b);
    }
    snap.bufs = keep;

    // GPU-only buffers: rawtri's for this size, without what the capture holds itself.
    let mut hidden: Vec<_> = crate::pvrexec::tri_hidden(&d).into_iter()
        .filter(|h| h.0 != l.vertex && h.0 != l.readback && h.0 != TS_BASE && h.0 != l.spm).collect();
    // The partial-render (SPM) buffer where the capture's USC SPM words name it: one page after the vendor's texture.
    let (wp, hp) = d.target.pow2();
    let spm_size = page(wp as u64 * hp as u64 * 4);
    let spm = l.image + l.image_size + 0x1000;
    let want = smelt_cmd::size::usc_spm_words(spm_size, spm);
    let got: Vec<u32> = (0..4).map(|k| word_at(&snap, d.programs.usc_tile_words + 4 * k).unwrap_or(0xdead)).collect();
    if got != want {
        return Err(format!("USC SPM words {got:08x?}: not SPM {spm:#x} size {spm_size:#x} ({want:08x?})"));
    }
    checks.push(format!("USC SPM words name SPM {spm:#x} size {spm_size:#x}; allocated there"));
    hidden.push((spm, spm_size, 0x8000_0333, "present SPM"));
    changes.push(format!("SPM buffer allocated at {spm:#x}+{spm_size:#x} (the vendor's, not in the capture's dump)"));
    changes.push(format!("GPU-only buffers: rawtri's {} for {w}x{h} (not the vertex/readback/image-state ones)", hidden.len()));
    // Large targets: the TA buffer where the capture's TA +0x10 points (3D +0x90 the same), the extra one after it.
    if l.ta_buf_size != 0 {
        let at = |w: &[u32], o: usize| w.get(o / 4).copied().unwrap_or(0) as u64 | (w.get(o / 4 + 1).copied().unwrap_or(0) as u64) << 32;
        let (t10, d90) = (at(&ta, 0x10), at(snap.parts.get("3D").ok_or("no 3D")?, 0x90));
        if t10 != d90 || t10 & 0xfff != 0 {
            return Err(format!("TA +0x10 {t10:#x} / 3D +0x90 {d90:#x}: not one page-aligned TA buffer"));
        }
        for h in hidden.iter_mut() {
            if h.0 == l.ta_buf {
                changes.push(format!("TA buffer at the capture's {t10:#x} (rawtri layout {:#x})", l.ta_buf));
                h.0 = t10;
            } else if l.extra_size != 0 && h.0 == l.extra {
                changes.push(format!("extra buffer at {:#x} (rawtri layout {:#x})", t10 + l.ta_buf_size, l.extra));
                h.0 = t10 + l.ta_buf_size;
            }
        }
    }

    // Every record as render() takes it; nothing overlaps.
    for b in &snap.bufs {
        let size = 4 * b.words.len() as u64;
        if size & 0xfff != 0 || size > MAX_RECORD as u64 || b.flags & 0x30 != 0x30 || b.flags & BIT63 != 0 {
            return Err(format!("record {:#x}: size {size:#x} flags {:#x} refused by render", b.va, b.flags));
        }
    }
    let mut r: Vec<(u64, u64, String)> = hidden.iter().map(|h| (h.0, h.1, format!("hidden {}", h.3))).collect();
    r.extend(snap.bufs.iter().map(|b| (b.va, 4 * b.words.len() as u64, "record".to_string())));
    r.push((vtex, tex_size, "our texture".into()));
    r.push((TS_BASE, TS_SIZE, "texture-state reservation".into()));
    r.push((SPILL.0, SPILL.1, "spill".into()));
    if !hidden.iter().any(|h| h.0 == l.image && h.1 >= l.image_size) {
        return Err("the target is not in the GPU-only list".into());
    }
    r.sort();
    for p in r.windows(2) {
        if p[0].0 + p[0].1 > p[1].0 {
            return Err(format!("overlap: {} {:#x}+{:#x} and {} {:#x}", p[0].2, p[0].0, p[0].1, p[1].2, p[1].0));
        }
    }
    checks.push(format!("{} ranges, no overlap; every record page-sized, <= 1 MiB, flags & 0x30", r.len()));

    // Every GPU mapping of the vendor's job (base/vendor_maps.txt, written by vmaps.py from the capture's log) is
    // here (record, GPU-only buffer, texture-state page, render's own spill/PM set-up) or dropped with a reason:
    // nothing we submit names it (exact high word after a low word inside it). Anything else refuses the kick.
    let maps = std::fs::read_to_string(base.join("vendor_maps.txt")).map_err(|e| format!("vendor_maps.txt (vmaps.py): {e}"))?;
    let words: Vec<&Vec<u32>> = snap.parts.values().chain(std::iter::once(&ta)).chain(snap.bufs.iter().map(|b| &b.words))
        .chain(tex_state.iter().map(|t| &t.1)).collect();
    let named = |va: u64, size: u64| words.iter().any(|w| w.windows(2).any(|p| {
        let a = p[0] as u64 | (p[1] as u64) << 32;
        a >= va && a < va + size.max(0x1000)
    }));
    let (mut here, mut dropped) = (0, 0);
    for l in maps.lines() {
        let t: Vec<u64> = l.split_whitespace().take(3).filter_map(|x| u64::from_str_radix(x, 16).ok()).collect();
        let [va, size, fl] = t[..] else { continue };
        let inside = |a: u64, n: u64| va >= a && va < a + n;
        let ok = snap.bufs.iter().any(|b| inside(b.va, 4 * b.words.len() as u64)) || hidden.iter().any(|h| inside(h.0, h.1))
            || inside(TS_BASE, TS_SIZE) || inside(SPILL.0, SPILL.1) || inside(0xfa_0000_0000, 0x80_0000_0000);
        if ok {
            here += 1;
            continue;
        }
        if named(va, size) {
            return Err(format!("vendor buffer {va:#x}+{size:#x} (flags {fl:#x}) is named by a word we submit but is not allocated"));
        }
        dropped += 1;
        changes.push(format!("vendor buffer {va:#x}+{size:#x} (flags {fl:#x}) not allocated: no submitted word names it{}",
            if fl & 0xfff == 0x331 { " (copy job)" } else if va == vtex_vendor { " (the vendor's texture, replaced)" } else { "" }));
    }
    checks.push(format!("vendor mappings: {here} here, {dropped} dropped with a reason, none named and missing"));

    // The draw block (VDM stream, PDS data area, push/literal/state constants, 3D PDS offsets) from our builder
    // draws::layout_prog_opt, compared with the capture word for word; refused on any difference not named here.
    let own = own_draw_block(&mut snap, w, h)?;
    checks.push(own);

    let replay = Replay { hidden, ta, tex_state, spill: None };
    Ok(Prepared { desc: d, snap, replay, tex_va: vtex, tex_size, changes, checks })
}

/// Writes the one-texture draw's block from `draws::layout_prog_opt` over the capture's and returns a summary.
/// Inputs from the capture (read, not built): the vertex/shared PDS code words and USC entries (the vendor's
/// gl_VertexIndex vertex program), the vertex PDS data block. Ours: push constants (the oversized triangle),
/// colour, literals (draws::LITERALS), the fragment descriptor DMA, vs_outputs 6, the layout.
fn own_draw_block(snap: &mut Snapshot, w: u32, h: u32) -> Result<String, String> {
    use smelt_cmd::draws::{layout_prog_opt, PDS};
    use smelt_cmd::present::{present_draw, Vendor};
    const STREAM: u64 = 0xeb_0000_2000;
    let rd = |s: &Snapshot, a: u64, n: usize| s.find(a, n).map(|(i, at)| s.bufs[i].words[at..at + n].to_vec()).ok_or(format!("{a:#x}+{n} words not in the input"));
    let st0 = rd(snap, STREAM, 40)?;
    let mut v = Vendor { st0: st0.clone(), ed: 0, sh_usc: rd(snap, PDS + st0[4] as u64, 8)?[6], vs: vec![] };
    let state = v.state();
    let full = rd(snap, state, 23)?;
    v.ed = full[5];
    v.vs = rd(snap, PDS + st0[24] as u64, ((st0[23] >> 1) & 0x1ff) as usize * 4)?;
    let pd = present_draw(&v, w, h)?;
    let o = layout_prog_opt(&pd.draws, &pd.ext, &pd.pipes, &pd.programs, &pd.progs, &pd.opts);
    let mut put: Vec<(u64, Vec<u32>)> = vec![(STREAM, o.stream.clone())];
    put.extend(o.objects.iter().cloned());
    let mut bad = Vec::new();
    let mut n = 0;
    for (a, ws) in &put {
        let old = rd(snap, *a, ws.len())?;
        for (k, (g, x)) in ws.iter().zip(&old).enumerate() {
            n += 1;
            let va = a + 4 * k as u64;
            if g != x {
                bad.push(format!("{va:#x} built {g:08x} capture {x:08x}"));
            }
        }
        let (i, at) = snap.find(*a, ws.len()).ok_or("vanished")?;
        snap.bufs[i].words[at..at + ws.len()].copy_from_slice(ws);
    }
    let d3 = snap.parts.get_mut("3D").ok_or("no 3D")?;
    for (off, v) in [(0x54, o.render_off), (0x1d0, o.bg_off), (0x1e8, o.eot_off)] {
        n += 1;
        if d3[off / 4] != v {
            bad.push(format!("3D +{off:#x} built {v:08x} capture {:08x}", d3[off / 4]));
        }
        d3[off / 4] = v;
    }
    if o.state0 != (state, full[4]) {
        bad.push(format!("state0 {:x?} capture ({state:#x}, {:#x})", o.state0, full[4]));
    }
    if !bad.is_empty() {
        return Err(format!("own draw block differs from the capture: {}", bad.join("; ")));
    }
    Ok(format!("draw block from draws::layout_prog_opt: {n} words equal to the capture"))
}

/// rawtri-form inputs of a prepared present (for `pvr/tools/ptrcheck.py`): tri.cmd, and tri_va.bin with the
/// texture-state pages (flag bit 63, as mkk03) and our texture as records.
pub fn dump(p: &Prepared, picture: &[u8], dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut c = Vec::new();
    for (name, n) in smelt_cmd::snap::PARTS {
        let w = if name == "TA" { &p.replay.ta } else { p.snap.parts.get(name).ok_or(format!("part {name}"))? };
        let mut b: Vec<u8> = w.iter().flat_map(|x| x.to_le_bytes()).collect();
        b.resize(n, 0);
        c.extend(b);
    }
    std::fs::write(dir.join("tri.cmd"), c).map_err(|e| e.to_string())?;
    let mut recs: Vec<(u64, u64, Vec<u8>)> = p.snap.bufs.iter().map(|b| (b.va, b.flags, b.words.iter().flat_map(|x| x.to_le_bytes()).collect())).collect();
    // rawtex inputs carry the PM meta table (every passing rawtex input has it; rawtex writes none): ours, fixed.rs.
    if !p.snap.bufs.iter().any(|b| b.va == smelt_cmd::fixed::PM_META) {
        let pm = smelt_cmd::fixed::all_blocks(&p.desc.layout).into_iter().find(|b| b.va == smelt_cmd::fixed::PM_META)
            .ok_or("fixed.rs: no PM meta block")?;
        recs.push((pm.va, 0x400_0133, pm.block.words.iter().flat_map(|x| x.to_le_bytes()).collect()));
    }
    recs.extend(p.replay.tex_state.iter().map(|(va, w)| (*va, 0x1833 | BIT63, w.iter().flat_map(|x| x.to_le_bytes()).collect())));
    let mut t = picture.to_vec();
    t.resize(p.tex_size as usize, 0);
    recs.push((p.tex_va, 0x33, t));
    recs.sort_by_key(|r| r.0);
    let mut v = Vec::new();
    for (va, fl, mut data) in recs {
        data.resize(page(data.len() as u64) as usize, 0);
        v.extend(va.to_le_bytes());
        v.extend((data.len() as u64).to_le_bytes());
        v.extend(fl.to_le_bytes());
        v.extend(data);
    }
    std::fs::write(dir.join("tri_va.bin"), v).map_err(|e| e.to_string())?;
    // The runner's GPU-only buffers, as ptrcheck arguments (--spm-alloc for the SPM one, --alloc for the others).
    let args: Vec<String> = p.replay.hidden.iter().map(|h| format!("{} {:x}:{:x}", if h.3 == "present SPM" { "--spm-alloc" } else { "--alloc" }, h.0, h.1)).collect();
    std::fs::write(dir.join("ptrcheck_args.txt"), args.join(" ") + "\n").map_err(|e| e.to_string())
}

/// Replaces a prepared present's input with one built by smelt-cmd `assemble` (present.rs `present_job`, written by
/// `assemble::write_tri`): commands and every buffer from `dir`. Our texture memfd stays the texture (the dir's copy
/// is dropped), the texture-state pages go to the heap as before, the runner's own GPU-only buffers must be zero
/// there (refused by name otherwise), and the PM meta page is dropped: phone_present's render allocates no page there
/// and writes no table (the passing replay went without it: the k03L mapping is exempted as PM range, never allocated).
pub fn use_assembled(p: &mut Prepared, dir: &Path) -> Result<Vec<String>, String> {
    let s = Snapshot::load_tri(dir)?;
    let mut notes = Vec::new();
    let mut bufs = Vec::new();
    let mut ts_seen = 0;
    for b in s.bufs {
        let n = 4 * b.words.len() as u64;
        let (g0, g1) = smelt_kmd::import::GUEST_WINDOW;
        if b.va != p.tex_va && b.va < g1 && b.va + n > g0 {
            // The import window holds wrapped host memory only; no own buffer has run there (vb_32x32, 20:30, drew nothing).
            return Err(format!("{:#x}+{n:#x}: a prepared buffer inside the import window {g0:#x}..{g1:#x}", b.va));
        }
        if b.va == p.tex_va {
            notes.push(format!("{:#x}: the texture, from our memfd (the input's copy not used)", b.va));
        } else if let Some(t) = p.replay.tex_state.iter_mut().find(|t| t.0 == b.va) {
            if t.1.len() != b.words.len() {
                return Err(format!("texture-state page {:#x}: {} words, the heap page has {}", b.va, b.words.len(), t.1.len()));
            }
            t.1 = b.words;
            ts_seen += 1;
        } else if b.va == smelt_cmd::fixed::PM_META {
            notes.push(format!("{:#x}: PM meta page dropped (phone_present runs without one, as the passing replay)", b.va));
        } else if let Some(h) = p.replay.hidden.iter().find(|h| b.va >= h.0 && b.va < h.0 + h.1) {
            if b.words.iter().any(|w| *w != 0) {
                return Err(format!("{:#x}+{n:#x}: inside the runner's GPU-only buffer {:#x} ({}) but not zero", b.va, h.0, h.3));
            }
        } else {
            bufs.push(b);
        }
    }
    if ts_seen != p.replay.tex_state.len() {
        return Err(format!("{} of {} texture-state pages in the input", ts_seen, p.replay.tex_state.len()));
    }
    p.replay.ta = s.parts.get("TA").cloned().ok_or("no TA")?;
    p.snap.parts = s.parts;
    notes.push(format!("assembled input {}: {} buffers, commands replaced", dir.display(), bufs.len()));
    p.snap.bufs = bufs;
    Ok(notes)
}
