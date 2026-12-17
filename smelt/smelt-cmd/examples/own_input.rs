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
    let (b, _) = passes::blur_pass(&d, &smelt_cmd::fixed::geom_ctx_input(), sync, d.clear, &[ops.draw.clone()], &[ops.ext.clone()],
        &[ops.pipe], &p, 0, &[Some(ops.prog.clone())], None).map_err(|e| e.to_string())?;
    // Single target: pass_draws cuts the render / background / end-of-tile blocks for build_with_pass, which then
    // takes the plain build path and does not write them; layout_prog's own blocks are the right ones [meas blur1].
    let o = smelt_cmd::draws::layout_prog(&[ops.draw.clone()], &[ops.ext.clone()], &[ops.pipe], &p, &[Some(ops.prog.clone())]);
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
    st[16] = 2; // [meas lod13, blur1: 2 in every textured capture, 0 in rawtri; meaning open]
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
        v.extend(b.va.to_le_bytes());
        v.extend((4 * b.words.len() as u64).to_le_bytes());
        v.extend(b.flags.to_le_bytes());
        v.extend(b.words.iter().flat_map(|x| x.to_le_bytes()));
    }
    std::fs::write(out.join("tri_va.bin"), v).map_err(|e| e.to_string())
}

fn main() -> Result<(), String> {
    let a: Vec<String> = std::env::args().collect();
    let (base, out) = (Path::new(&a[1]), Path::new(&a[2]));
    let snap = Snapshot::load_tri(base)?;
    let ops = operands_from(&|va, n| rd(&snap, va, n), STREAM)?;
    eprintln!("operands: {:x?}\n{:x?}\nconsts {:x} pds_data {:x}", ops.pipe, ops.prog, ops.programs.consts, ops.programs.pds_data);
    let s = build(&snap, &ops)?;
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
    write(&s, out)
}
