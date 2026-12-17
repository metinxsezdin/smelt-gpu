//! own_input BASE OUT: our own single-target textured draw (blur pass shape, ATTACH-NOTES 17) over a mkk03 base.
//!
//! BASE = mkk03.py output of a one-draw, one-output, linear 32x32 BGRA8 fulllog capture (tri.cmd, tri_va.bin; vendor
//! data, scratchpad only). The compiled programs' side is read from BASE at run time (`draws::operands_from`): USC
//! entries, PDS code words, DMA destinations and sizes, literal contents, descriptor addresses, push block. Everything
//! else is built here: `passes::blur_pass` (commands, pass blocks, constants), `draws::layout_prog` (VDM stream, PDS
//! data, literal placement, state, records, term), and written over BASE into OUT. Every word that differs from BASE
//! is listed (`DIFF where va/offset base ours`), so a run tests our words and nothing else.
//!
//! Drop-in points (other agents): a generated fragment program replaces `ops.prog.lits`, `ops.prog.frag`,
//! `ops.pipe.usc_frag` (and writes its code at that address); several vertex attributes / a uniform-buffer matrix go
//! in `ops.prog.shared` and `ops.ext.bindings`. See `build()`.
use smelt_cmd::draws::{operands_from, Operands, PDS};
use smelt_cmd::snap::{Snapshot, PARTS};
use smelt_cmd::{passes, Desc, Format, Target, Tiling};
use std::path::Path;

const STREAM: u64 = 0xeb_0000_2000;

fn rd(s: &Snapshot, a: u64, n: usize) -> Option<Vec<u32>> {
    s.find(a, n).map(|(i, at)| s.bufs[i].words[at..at + n].to_vec())
}

fn put(s: &mut Snapshot, a: u64, w: &[u32], what: &str) -> Result<(), String> {
    let (i, at) = s.find(a, w.len()).ok_or(format!("{what}: no buffer at {a:#x} for {} words", w.len()))?;
    s.bufs[i].words[at..at + w.len()].copy_from_slice(w);
    Ok(())
}

/// Builds our words over `base` for the operands `ops`. Returns the new snapshot.
pub fn build(base: &Snapshot, ops: &Operands) -> Result<Snapshot, String> {
    let mut s = base.clone();
    let mut d = Desc::new(Target { width: 32, height: 32, tiling: Tiling::Linear, format: Format::Bgra8 });
    let sync = base.parts["TA"][0xa0 / 4];
    let mut p = ops.programs.clone();
    p.clear = d.clear;
    d.programs.pds_heap = PDS;
    // Allocator positions a sampled texture moves (inputs here, from the base; not modelled by Layout::vendor):
    // constants (the shared block's push DMA), state record (TA +0x18), SPM buffer (SPM texture state word 2).
    d.layout.consts = p.consts;
    let ta = &base.parts["TA"];
    d.layout.state_record = ta[0x18 / 4] as u64 | ((ta[0x1c / 4] & 0xff) as u64) << 32; // hi 0x20080: bits 32-39 in the low byte
    d.layout.spm = 0x80_0000_0000 | rd(base, 0xf0_4001_0028, 1).ok_or("no SPM texture state")?[0] as u64;
    p.eot_word = 0x0400_3100; // [meas lod13, blur1: every textured capture; rawtri 0x04001100]
    let (b, o) = passes::blur_pass(&d, &smelt_cmd::fixed::geom_ctx_input(), sync, d.clear, &[ops.draw.clone()], &[ops.ext.clone()],
        &[ops.pipe], &p, 0, &[Some(ops.prog.clone())], None).map_err(|e| e.to_string())?;
    // the draws part (stream, PDS data area with the pass blocks, constants) comes from blur_pass (passes.rs 9783224)
    // Of the single-target build keep the commands and the image / texture states. Its constants block, VDM stream
    // and PDS data patches belong to rawtri's one-triangle layout (layout_prog replaces them); its TDM stream, TDM PDS
    // data and copy source state are for the copy rawtex does not send.
    let keep = |n: &str| n.contains("image state") && !n.contains("copy source") || n.contains("texture state");
    let consts_blk = b.mem.iter().find(|m| m.va == d.layout.consts).ok_or("no constants block")?.block.words.clone();
    let mut b = b;
    b.mem.retain(|m| keep(m.block.name));
    // textured runs: the colour target's image state sits at 0xf040031000 (0xf040011000 holds a 4x4 state of the
    // sampled image, not modelled: the base's stays) [meas blur1]
    for m in b.mem.iter_mut().filter(|m| m.block.name == "colour target image state") {
        m.va = 0xf0_4003_1000;
    }
    // USC size bit (rawtri linear form 0x80004400; textured captures 0x80004420, mkrawtex LINEAR): the base's stays
    b.bits.clear();
    s.apply(&b)?;
    // rawtex sends no TDM copy (linear target read directly): the base's TDM part (zero) stays
    s.parts.insert("TDM", base.parts["TDM"].clone());
    // draw 0's full state (build.rs consts +0x110, 23 words) at layout_prog's place, with our fragment data offset
    // and the vertex output count (word 15 bits 24-31, [meas lod13: 6 outputs 0x06010000, rawtri 4 0x04010000])
    let mut st = consts_blk[0x110 / 4..0x110 / 4 + 23].to_vec();
    st[4] = o.state0.1;
    st[5] |= 0x8000_0000; // [meas lod13, blur1: set in every textured capture, clear in rawtri; meaning open]
    st[16] = ops.prog.vs_outputs - 4; // [meas: 2 with 6 outputs (lod13, blur1, blurC), 4 with 8 (f2_fma2), 0 in rawtri (4); varying words]
    st[15] = st[15] & 0x00ff_ffff | ops.prog.vs_outputs << 24;
    put(&mut s, o.state0.0, &st, "draw 0 full state")?;
    // fixed program blocks (fixed::all_blocks, PDS page 0): not in a mkk03 base; the base's own code stays
    for (a, w) in &o.objects {
        put(&mut s, *a, w, "draws object")?;
    }
    put(&mut s, STREAM, &o.stream, "VDM stream")?;
    // the state record is where TA +0x18 points (cap24); words 0 and 2
    let sr = d.layout.state_record;
    put(&mut s, sr, &[o.state_record[0]], "state record word 0")?;
    put(&mut s, sr + 8, &[o.state_record[1]], "state record word 2")?;
    let d3 = s.parts.get_mut("3D").unwrap();
    for (off, v) in [(0x54, o.render_off), (0x1d0, o.bg_off), (0x1e8, o.eot_off)] {
        d3[off / 4] = v;
    }
    // DOUTU second word of the fragment block: layout_prog writes 2 (cap19: the fragment program writes the
    // outputs); a per-draw program that only writes shared registers (blurBL 0xe000249900) has 0 [meas blurBL]
    if ops.prog.frag_doutu {
        let fs = PDS + o.state0.1 as u64;
        let u = ((ops.pipe.usc_frag - smelt_cmd::draws::USC) >> 2) as u32;
        let blk = rd(&s, fs, 16).ok_or("fragment block")?;
        let i = blk.iter().position(|&w| w == u).ok_or("DOUTU word not in the fragment block")?;
        let hi = rd(base, fs + 4 * i as u64 + 4, 1).ok_or("base DOUTU")?[0];
        put(&mut s, fs + 4 * i as u64 + 4, &[hi], "DOUTU second word (from the base: program kind)")?;
    }
    Ok(s)
}

fn write(s: &Snapshot, out: &Path) -> Result<(), String> {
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
        // rawtex flags of the PDS data page and the 0xf040011000 state page: 0x333 as in the inputs that passed
        // (hm_asm2, k03full; pageclass.py), not the capture's copy-path 0x331
        let flags = if [0xda_0001_f000, 0xf0_4001_1000].contains(&b.va) && b.flags == 0x331 { 0x333 } else { b.flags };
        v.extend(b.va.to_le_bytes());
        v.extend((4 * b.words.len() as u64).to_le_bytes());
        v.extend(flags.to_le_bytes());
        v.extend(b.words.iter().flat_map(|x| x.to_le_bytes()));
    }
    std::fs::write(out.join("tri_va.bin"), v).map_err(|e| e.to_string())
}

/// The driver's own CPU-visible buffers a fulllog capture does not dump but rawtri's sz32 input holds (as
/// platform pvrpresent::DRIVER_BUFS, 7b852bb): PDS page 0, USC page 0, 0x8000000000.., image-entry buffer, ctxF +8.
const DRIVER_BUFS: [u64; 7] = [0x80_0000_0000, 0x80_0002_1000, 0x80_0002_2000, 0x80_0012_0000, 0xda_0000_0000, 0xe0_0000_0000, 0xf0_0000_0000];
/// Texture-state and image-state pages every textured input needs (0xf040031000 colour target and companions).
const STATE_PAGES: [u64; 5] = [0xf0_0001_0000, 0xf0_4000_f000, 0xf0_4001_0000, 0xf0_4001_1000, 0xf0_4003_1000];
/// Our own 4x4 RGBA8 linear texture (rawtex --guest TEX_VA makes it guest memory): 16 distinct texels.
const TEX_VA: u64 = 0x80_0037_0000;
const IMAGE_ENTRY: u64 = 0xf0_0001_0020;
pub fn own_texels() -> [u32; 16] {
    std::array::from_fn(|i| 0xff00_0000 | (0x11 * (i as u32 + 1)) << 16 | (0xf0 - 0x0f * i as u32) << 8 | (0x30 + 0x09 * ((5 * i as u32) % 16)))
}

/// After the word-for-word comparison: driver buffers from `fill`, our own linear texture at TEX_VA with its
/// image entry (texstate::guest_linear_image), and the completeness check. Returns the lines to report.
fn finish(s: &mut Snapshot, fill: Option<&Path>) -> Result<Vec<String>, String> {
    let mut r = Vec::new();
    if let Some(f) = fill {
        let src = Snapshot::load_tri(f)?;
        for va in DRIVER_BUFS {
            if s.bufs.iter().any(|b| b.va == va) {
                continue;
            }
            let b = src.bufs.iter().find(|b| b.va == va).ok_or(format!("{}: no record at {va:#x}", f.display()))?;
            r.push(format!("FILL {va:#x} {:#x} bytes flags {:#x} from {}", 4 * b.words.len(), b.flags, f.display()));
            s.bufs.push(b.clone());
        }
    }
    s.bufs.retain(|b| b.va != TEX_VA);
    let mut words = vec![0u32; 0x400];
    words[..16].copy_from_slice(&own_texels());
    s.bufs.push(smelt_cmd::snap::Buf { va: TEX_VA, flags: 0x333, words });
    s.bufs.sort_by_key(|b| b.va);
    let e = smelt_cmd::texstate::guest_linear_image(TEX_VA, 0x1000, 0, 4, 4, smelt_cmd::texstate::Format::Rgba8, "rgba", 16, 1)?;
    put(s, IMAGE_ENTRY, &e, "image entry")?;
    r.push(format!("TEXTURE own 4x4 RGBA8 linear at {TEX_VA:#x} (pitch 16), entry {IMAGE_ENTRY:#x} = {e:08x?}"));
    let miss: Vec<String> = DRIVER_BUFS.iter().chain(&STATE_PAGES).filter(|&&v| s.find(v, 1).is_none()).map(|v| format!("{v:#x}")).collect();
    r.push(if miss.is_empty() { "COMPLETE driver buffers and state pages present".into() } else { format!("INCOMPLETE missing {}", miss.join(" ")) });
    Ok(r)
}

fn main() -> Result<(), String> {
    let a: Vec<String> = std::env::args().collect();
    let (base, out) = (Path::new(&a[1]), Path::new(&a[2]));
    let fill = a.iter().position(|x| x == "--fill").map(|i| Path::new(&a[i + 1]));
    let snap = Snapshot::load_tri(base)?;
    let mut ops = operands_from(&|va, n| rd(&snap, va, n), STREAM)?;
    // --lit K WORDS: our own literal block K (comma-separated hex, same length as the captured one)
    let hexs = |t: &str| t.split(',').map(|x| u32::from_str_radix(x, 16).map_err(|e| e.to_string())).collect::<Result<Vec<u32>, String>>();
    if let Some(i) = a.iter().position(|x| x == "--lit") {
        let k: usize = a[i + 1].parse().map_err(|_| "--lit K")?;
        let w = hexs(&a[i + 2])?;
        if w.len() != ops.prog.lits[k].len() {
            return Err(format!("--lit {k}: {} words, the captured block has {}", w.len(), ops.prog.lits[k].len()));
        }
        ops.prog.lits[k] = w;
    }
    eprintln!("operands: {:x?}\n{:x?}\nconsts {:x} pds_data {:x}", ops.pipe, ops.prog, ops.programs.consts, ops.programs.pds_data);
    let mut s = build(&snap, &ops)?;
    // --prog VA FILE (repeatable): our program words (hex, whitespace separated) at USC address VA, replacing the
    // capture's. Slot = VA up to the next program entry (pipe entries, other --prog addresses) or the buffer end; a
    // program longer than its slot is refused. The words that differ from the capture are listed below with the rest.
    let progs: Vec<(u64, Vec<u32>)> = a.iter().enumerate().filter(|(_, x)| *x == "--prog").map(|(i, _)| -> Result<(u64, Vec<u32>), String> {
        let va = u64::from_str_radix(a[i + 1].trim_start_matches("0x"), 16).map_err(|e| e.to_string())?;
        let t = std::fs::read_to_string(&a[i + 2]).map_err(|e| format!("{}: {e}", a[i + 2]))?;
        let w = t.split_whitespace().map(|x| u32::from_str_radix(x.trim_start_matches("0x"), 16).map_err(|e| e.to_string())).collect::<Result<Vec<u32>, String>>()?;
        Ok((va, w))
    }).collect::<Result<_, _>>()?;
    for (va, w) in &progs {
        let (bi, _) = s.find(*va, 1).ok_or(format!("--prog {va:#x}: no buffer"))?;
        let bend = s.bufs[bi].va + 4 * s.bufs[bi].words.len() as u64;
        let end = [ops.pipe.usc_vs, ops.pipe.usc_sh, ops.pipe.usc_frag].into_iter().chain(progs.iter().map(|p| p.0))
            .filter(|&x| x > *va).fold(bend, u64::min);
        let slot = ((end - va) / 4) as usize;
        if w.is_empty() || w.len() > slot {
            return Err(format!("--prog {va:#x}: {} words, slot {slot} words (to {end:#x})", w.len()));
        }
        put(&mut s, *va, w, "--prog")?;
        println!("PROG {va:#x} {} words, slot {slot} words (to {end:#x})", w.len());
    }
    let mut n = 0;
    for (name, _) in PARTS {
        for (i, (x, y)) in snap.parts[name].iter().zip(&s.parts[name]).enumerate() {
            if x != y {
                println!("DIFF {name} +{:#x} {x:08x} {y:08x}", 4 * i);
                n += 1;
            }
        }
    }
    for (b0, b1) in snap.bufs.iter().zip(&s.bufs) {
        for (i, (x, y)) in b0.words.iter().zip(&b1.words).enumerate() {
            if x != y {
                println!("DIFF va {:#x} {x:08x} {y:08x}", b0.va + 4 * i as u64);
                n += 1;
            }
        }
    }
    println!("TOTAL {n} words differ");
    let mut s = s;
    for l in finish(&mut s, fill)? {
        println!("{l}");
    }
    // --mem VA WORDS (repeatable): our own words in a prepared buffer (uniform buffer, texels), after the comparison
    for i in a.iter().enumerate().filter(|(_, x)| *x == "--mem").map(|(i, _)| i) {
        let va = u64::from_str_radix(a[i + 1].trim_start_matches("0x"), 16).map_err(|e| e.to_string())?;
        let w = hexs(&a[i + 2])?;
        put(&mut s, va, &w, "--mem")?;
        println!("MEM {va:#x} {}", w.iter().map(|x| format!("{x:08x}")).collect::<Vec<_>>().join(" "));
    }
    write(&s, out)
}
