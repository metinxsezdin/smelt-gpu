//! A chain of levels put into the texture unit's own order by the GPU: a pass of ours that samples the levels, each a picture in rows, and draws them where [`crate::uimips::place`] would have written them. Off, and in
//! no row yet: SHARED-TARGETS.md, 18 (groups), is what it is for. There the CPU waits for the row's jobs, reads the levels, places them and writes them, while Vulkan waits.
//!
//! **One picture.** All levels of a chain lie one behind the other, each a block of 4 to a power, and the texture unit's order gives a square of 2^m by 2^m at a multiple of 4^m the same inner order as any other. So the
//! whole chain IS one picture in that order, [`Order::size`] large, in which every level is one rectangle or a few ([`Order::quads`], 3 to 21 for the 127 chains of run1). Nothing of the shader's has to know the order: the
//! target does, by two words of the 3D command ([`Desc::in_texture_order`]).
//!
//! **No program of ours.** iOS's own pipeline for a picture as it is, opaque, its coordinate held to four limits ([`CARRIER`]) copies a texel to a pixel: 8 bits to a half and back are exact, and so is times one. The sampler is
//! the nearest one, at the texels' middles.
//!
//! **Refused by name:** RGBA16F (`levels-format`: uncompressed in this order it was never captured as a target, and 5 of run1's 1,887 readings want it), what [`crate::uimips::refusal`] refuses, and a pipeline that wants more.

use std::collections::BTreeMap;
use std::sync::Arc;

use smelt_cmd::desc::Desc;
use smelt_cmd::draws::Rect;
use smelt_cmd::multi::Topology;

use crate::pushbind::{Kind, Stage};
use crate::uimips::{self, extent};
use crate::uipass::{BGRA8, Bind, Draw, Pipe, Sampler, Texture, Ui};

/// The pipeline's fragment function, constants and colours in the log (`uiown`): `fixed_frag_lph_cph` into BGRA8, RGBA16F and R32F, of which it writes the first.
pub const CARRIER: &str = "70bf2a68";
/// A target's widest: with it every chain of 448x960 stays under [`crate::uipass::WIDE`].
const WIDEST: u32 = 9;

/// A rectangle of a level, and where it goes in the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quad { pub level: u32, pub from: (u32, u32), pub size: (u32, u32), pub to: (u32, u32) }

/// A chain as one picture in the texture unit's order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    /// The target's size. Its height ends with the chain, not at a power of two.
    pub size: (u32, u32),
    pub quads: Vec<Quad>,
    /// Bytes of the chain ([`uimips::offsets`]'s last); the target's memory is as long or longer.
    pub bytes: u64,
}

/// Where texel `i` of a picture of 2^c by 2^d lies: every other bit is x's, from the lowest on, as long as both have some.
fn place_of(i: u32, c: u32, d: u32) -> (u32, u32) {
    let m = c.min(d);
    let (x, y) = (0..m).fold((0, 0), |(x, y), k| (x | (i >> (2 * k) & 1) << k, y | (i >> (2 * k + 1) & 1) << k));
    let rest = i >> (2 * m) << m;
    if c > d { (x | rest, y) } else { (x, y | rest) }
}

/// The squares of 2^m by 2^m that `w` by `h` texels in the order of `of` begin: number, column, row.
fn squares(w: u32, h: u32, of: (u32, u32)) -> (u32, impl Iterator<Item = (u32, u32, u32)>) {
    let m = of.0.min(of.1).ilog2();
    let wide = of.0 > of.1;
    (m, (0..of.0.max(of.1) >> m).map(move |j| if wide { (j, j << m, 0) } else { (j, 0, j << m) }).filter(move |&(_, x, y)| x < w && y < h))
}

impl Order {
    pub fn of(format: u64, w: u32, h: u32, levels: u32) -> Result<Order, String> {
        if format != BGRA8 { return Err(format!("refused: levels-format: MTLPixelFormat {format}: uncompressed in the texture unit's order only BGRA8 was captured as a target")) }
        if let Some(why) = uimips::refusal(format as u32, w, h, levels) { return Err(format!("refused: ui-mipmaps: {why}")) }
        let at = uimips::offsets(w, h, levels, 4);
        let texels = (at[levels as usize] / 4) as u32;
        let bits = texels.next_power_of_two().ilog2();
        let c = bits.div_ceil(2).min(WIDEST);
        let d = bits - c;
        let (mut quads, mut rows) = (vec![], 0);
        for l in 0..levels {
            let first = (at[l as usize] / 4) as u32;
            // Its own size gives the order of a level's texels, its block only where the next one begins.
            let (lw, lh) = (extent(w, l), extent(h, l));
            let (m, all) = squares(lw, lh, (lw.next_power_of_two(), lh.next_power_of_two()));
            for (j, x, y) in all {
                let i = first + (j << (2 * m));
                if i % (1 << (2 * m)) != 0 || m > c.min(d) { return Err(format!("refused: levels-order: level {l} of {w}x{h} begins at texel {first:#x}")) }
                quads.push(Quad { level: l, from: (x, y), size: ((lw - x).min(1 << m), (lh - y).min(1 << m)), to: place_of(i, c, d) });
            }
            let block = (extent(w.next_power_of_two(), l), extent(h.next_power_of_two(), l));
            let (m, all) = squares(block.0, block.1, block);
            rows = all.map(|(j, ..)| place_of(first + (j << (2 * m)), c, d).1 + (1 << m)).fold(rows, u32::max);
        }
        // Another logarithm would be another order.
        let size = (1 << c, rows.next_multiple_of(32).min(1 << d));
        if size.1.next_power_of_two() != 1 << d { return Err(format!("refused: levels-order: {rows} rows of {}", 1 << d)) }
        Ok(Order { size, quads, bytes: at[levels as usize] })
    }

    /// A word of the target that no level covers, by its byte: the pass writes zero there, always. Somebody who writes another word there first sees by it whether the job was dropped, whatever the levels hold.
    pub fn witness(&self) -> Option<u64> {
        let (c, d) = (self.size.0.ilog2(), self.size.1.next_power_of_two().ilog2());
        let inside = |(x, y): (u32, u32), q: &Quad| (q.to.0..q.to.0 + q.size.0).contains(&x) && (q.to.1..q.to.1 + q.size.1).contains(&y);
        (0..1u32 << (c + d)).rev().find(|&i| { let p = place_of(i, c, d); p.1 < self.size.1 && !self.quads.iter().any(|q| inside(p, q)) }).map(|i| 4 * i as u64)
    }

    /// The target, its image at `va`. Its memory is whole pages, and [`Order::bytes`] of it are the chain.
    pub fn target(&self, va: u64) -> Desc {
        let mut d = Desc::in_texture_order(self.size.0, self.size.1);
        // As every job of ours that is not of a captured size (`ReplayKicker::on`).
        (d.layout.image, d.force) = (va, true);
        d
    }
}

/// Bytes 144 to 151 of iOS's fragment block are four halves, one of them the display's share, and 192 to 207 the limits of the coordinate. The rest the pipeline does not read.
fn block() -> Vec<u8> {
    let mut b = vec![0; 512];
    for i in 0..4 { b[144 + 2 * i..][..2].copy_from_slice(&0x3c00u16.to_le_bytes()) }
    for (i, x) in [0f32, 0., 1., 1.].iter().enumerate() { b[192 + 4 * i..][..4].copy_from_slice(&x.to_le_bytes()) }
    b
}

/// The levels as pictures of one level each, without texels: for a job that finds them in memory of their own (`uipass::Outside`).
pub fn textures(w: u32, h: u32, levels: u32) -> Vec<Texture> {
    (0..levels).map(|l| Texture { format: BGRA8 as u32, swizzle: [2, 3, 4, 5], width: extent(w, l), height: extent(h, l), word: (BGRA8 as u32) << 16, levels: 1, bytes: Arc::default() }).collect()
}

/// The pass: `pipe` is [`CARRIER`]'s, `sampler` takes the nearest texel, `levels` are the chain's, each a picture of one level. A draw for each level.
pub fn ui(order: &Order, pipe: &Pipe, sampler: Sampler, levels: Vec<Texture>) -> Result<Ui, String> {
    let n = order.quads.iter().map(|q| q.level + 1).max().unwrap_or(0) as usize;
    if levels.len() != n || levels.iter().any(|t| t.format as u64 != BGRA8 || t.levels != 1) { return Err(format!("refused: levels-source: {} pictures for {n} levels", levels.len())) }
    // The nearest texel, held to the edge, coordinates from 0 to 1: any other mixes texels.
    if sampler.word != 0 || sampler.entries[0][1] & 0xffff != 0x4000 { return Err(format!("refused: levels-sampler: {:08x?}, word {}", sampler.entries[0], sampler.word)) }
    let mut buffers: Vec<Arc<Vec<u8>>> = vec![];
    let mut bind = |v: Vec<u8>| { buffers.push(Arc::new(v)); Bind { buffer: buffers.len() - 1, offset: 0 } };
    let floats = |x: &[f32], n: usize| { let mut v: Vec<u8> = x.iter().flat_map(|x| x.to_le_bytes()).collect(); v.resize(n.max(v.len()), 0); v };
    // Positions are clip space's already, coordinates the texture's.
    let one = bind(floats(&[1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.], 0x100));
    let (straight, share, bias) = (bind(floats(&[1., 1., 0., 0.], 0x40)), bind(block()), bind(floats(&[0.], 0x40)));
    let (w, h) = (order.size.0 as f32, order.size.1 as f32);
    let mut draws = vec![];
    for (l, t) in levels.iter().enumerate() {
        let (mut corners, mut index, mut k) = (vec![], vec![], 0u16);
        for q in order.quads.iter().filter(|q| q.level as usize == l) {
            for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (dx, dy) = (i * q.size.0, j * q.size.1);
                let (x, y) = ((q.to.0 + dx) as f32, (q.to.1 + dy) as f32);
                let (u, v) = ((q.from.0 + dx) as f32 / t.width as f32, (q.from.1 + dy) as f32 / t.height as f32);
                corners.extend(floats(&[2. * x / w - 1., 1. - 2. * y / h, 0., 1., u, v], 48));
            }
            index.extend([0, 1, 2, 2, 1, 3].map(|i| k + i));
            k += 4;
        }
        let mut d = Draw {
            pipe: 0, buffers: BTreeMap::from([((Stage::Vertex, 1), bind(corners)), ((Stage::Vertex, 2), one), ((Stage::Vertex, 3), straight)]), textures: BTreeMap::new(), samplers: BTreeMap::new(),
            topology: Topology::Triangles, count: index.len() as u32, index: Some((bind(index.iter().flat_map(|i| i.to_le_bytes()).collect()), 16)), instances: 1, first: 0, base_vertex: 0,
            scissor: Rect { x: 0, y: 0, w: order.size.0, h: order.size.1 }, viewport: order.size,
        };
        for f in pipe.push.fields.iter().filter(|f| f.stage == Stage::Fragment) {
            match f.kind {
                Kind::Buffer { slot: 1, .. } => { d.buffers.insert((f.stage, 1), share); }
                Kind::Buffer { slot: 2, .. } => { d.buffers.insert((f.stage, 2), bias); }
                Kind::Texture { slot } => { d.textures.insert((f.stage, slot), l); }
                Kind::Sampler { slot } => { d.samplers.insert((f.stage, slot), 0); }
                Kind::Bounds { .. } | Kind::ZeroAddress => {}
                k => return Err(format!("refused: levels-pipe: it wants {k:?}")),
            }
        }
        if (d.textures.len(), d.samplers.len()) != (1, 1) { return Err(format!("refused: levels-pipe: {} textures and {} samplers", d.textures.len(), d.samplers.len())) }
        draws.push(d);
    }
    // What no level covers is zero, as `place` leaves it.
    Ok(Ui { width: order.size.0, height: order.size.1, depth: None, format: BGRA8, load: false, undefined: false, clear: [0; 2], pipes: vec![pipe.clone()], draws, buffers, textures: levels, samplers: vec![sampler] })
}

/// A finished job of this kind out of a file: finished again for a target of `size`, in the texture unit's order or (`plain`) in rows, it must change no word. Its Desc and its TA command.
#[cfg(feature = "ui")]
pub fn known(kicker: &crate::iosgpu::ReplayKicker, s: &smelt_cmd::snap::Snapshot, size: (u32, u32), plain: bool) -> Result<(Desc, Vec<u32>), String> {
    use smelt_cmd::desc::{Format, Target, Tiling};
    let va = kicker.desc.layout.image;
    let mut d = if plain { Desc::new(Target { width: size.0, height: size.1, tiling: Tiling::Linear, format: Format::Bgra8 }) } else { Desc::in_texture_order(size.0, size.1) };
    (d.layout.image, d.force) = (va, true);
    let (desc, mut t) = kicker.beside(d).finish_as(size, s, false).map_err(|e| format!("refused: levels-known: {e:?}"))?;
    let ta = crate::uishared::round_to_8(&desc, &mut t).map_err(|e| format!("refused: levels-known: {}", e.1))?;
    if t.bufs != s.bufs || t.parts != s.parts { return Err("refused: levels-known: finished again it is another job".into()) }
    Ok((desc, ta))
}

#[cfg(all(test, feature = "ui"))]
mod tests {
    use super::*;
    use crate::hybrid::tests::kicker_into;
    use crate::iosgpu::ReplayKicker;
    use crate::uiown::{side, tests::dumped};
    use crate::uipass::tests::{rd, region};
    use crate::uipass::{IMAGES, Outside, Pipes, STREAM, Span};
    use smelt_cmd::multi;
    use smelt_cmd::snap::{Buf, Snapshot};

    /// Every chain of BGRA8 that a pass of run1 read whole after its own row had drawn it: width, height, levels.
    const CHAINS: [(u32, u32, u32); 123] = [
        (32, 124, 4), (32, 128, 4), (36, 124, 4), (36, 128, 4), (40, 88, 4), (40, 124, 4), (40, 128, 4), (48, 12, 2), (48, 88, 4), (48, 124, 4),
        (48, 128, 4), (52, 124, 4), (52, 128, 4), (56, 88, 4), (56, 124, 4), (56, 128, 4), (60, 128, 4), (62, 38, 3), (62, 42, 3), (62, 50, 3),
        (62, 52, 3), (64, 88, 4), (64, 124, 4), (64, 128, 4), (68, 128, 4), (72, 88, 4), (72, 124, 4), (72, 128, 4), (76, 128, 4), (80, 88, 4),
        (80, 124, 4), (80, 128, 4), (84, 124, 4), (84, 128, 4), (88, 88, 4), (96, 88, 4), (100, 124, 4), (104, 32, 3), (104, 88, 4), (104, 128, 4),
        (110, 16, 3), (110, 18, 3), (110, 22, 3), (110, 32, 3), (112, 124, 4), (112, 128, 4), (116, 124, 4), (116, 128, 4), (120, 112, 4), (120, 124, 4),
        (120, 128, 4), (124, 124, 4), (124, 128, 4), (128, 112, 4), (128, 124, 4), (128, 128, 4), (136, 112, 4), (144, 112, 4), (144, 124, 4), (152, 124, 4),
        (160, 112, 4), (160, 124, 4), (160, 160, 5), (160, 240, 5), (168, 112, 4), (168, 124, 4), (172, 124, 4), (176, 112, 4), (176, 124, 4), (180, 124, 4),
        (184, 112, 4), (184, 124, 4), (188, 124, 4), (192, 112, 4), (192, 124, 4), (192, 192, 5), (192, 224, 4), (192, 256, 5), (196, 124, 4), (200, 112, 4),
        (200, 124, 4), (204, 124, 4), (208, 112, 4), (208, 124, 4), (208, 192, 5), (212, 124, 4), (216, 112, 4), (216, 124, 4), (224, 112, 4), (224, 224, 5),
        (224, 320, 4), (224, 328, 4), (224, 336, 4), (224, 464, 4), (240, 224, 5), (240, 240, 5), (256, 144, 5), (256, 160, 5), (256, 176, 5), (256, 240, 5),
        (256, 256, 5), (256, 272, 5), (304, 128, 5), (320, 128, 5), (352, 144, 5), (368, 144, 5), (384, 144, 5), (384, 160, 5), (384, 576, 5), (400, 160, 5),
        (416, 160, 5), (448, 112, 5), (448, 144, 5), (448, 400, 5), (448, 528, 5), (448, 560, 5), (448, 720, 5), (448, 768, 5), (448, 928, 5), (448, 960, 5),
        (512, 160, 6), (512, 192, 6), (512, 224, 6),
    ];

    /// Texels that are all different, none of them zero.
    fn rows(w: u32, h: u32, n: u32) -> Vec<u8> { (0..uimips::rows_bytes(w, h, n, 4) as u32 / 4).flat_map(|i| (i + 1).wrapping_mul(0x9e37_79b1).to_le_bytes()).collect() }

    /// The levels as pictures of their own.
    fn pictures(all: &[u8], w: u32, h: u32, n: u32) -> Vec<Texture> {
        textures(w, h, n).into_iter().zip(0..).map(|(t, l)| Texture { bytes: Arc::new(uimips::level_rows(all, w, h, l, 4).unwrap().to_vec()), ..t }).collect()
    }

    /// The carrier as the phone's cache has it, and a nearest sampler of iOS's.
    struct Lent { pass: crate::uiown::tests::Pass, pipes: Pipes, pipe: Pipe, sampler: Sampler }
    fn lent() -> Option<Lent> {
        let pass = dumped("step3/smelt-ui/into-2")?;
        let (_, from) = crate::uiown::tests::again(&pass, None, &(0..pass.recs.len()).collect::<Vec<_>>());
        let sampler = *from.samplers.iter().find(|s| s.word == 0).expect("a nearest sampler");
        let kept = crate::uicache::kept_compiles(&std::path::PathBuf::from(std::env::var("PVRSP").ok()?).join("uicache3"));
        let (push, f) = kept.iter().find_map(|(key, f)| { let (r, p) = crate::uiown::tests::pipelines(&format!("pipelines {key}\ntextures ")).pop()?; side(&r).starts_with(CARRIER).then_some((p, f)) }).expect("not in the cache");
        let mut pipes = Pipes::default();
        let pipe = pipes.add(f, push).unwrap();
        assert_eq!(pipe.colour0, Some(2));
        Some(Lent { pass, pipes, pipe, sampler })
    }

    /// The job as it would go: its target, its memory, its TA command.
    fn job(l: &Lent, kicker: &ReplayKicker, order: &Order, ui: &Ui) -> Result<(Desc, Snapshot, Vec<u32>), String> { job_with(l, kicker, order, ui, BTreeMap::new()) }
    fn job_with(l: &Lent, kicker: &ReplayKicker, order: &Order, ui: &Ui, textures: BTreeMap<usize, Span>) -> Result<(Desc, Snapshot, Vec<u32>), String> {
        let kicker = kicker.beside(order.target(kicker.desc.layout.image));
        let outside = Outside { own_size: true, textures, ..Outside::default() };
        let job = crate::uipass::build_beside(&l.pass.base, &l.pipes, ui, None, &outside)?;
        let (desc, mut s) = kicker.finish_as(order.size, &job.snap, ui.load).map_err(|e| format!("{e:?}"))?;
        let ta = crate::uishared::round_to_8(&desc, &mut s).map_err(|e| e.1)?;
        crate::uipass::check_beside(&l.pass.base, &s, &job, ui, &l.pipes, &desc, &crate::pvrexec::reserved(&desc), &outside)?;
        Ok((desc, s, ta))
    }

    /// What the GPU makes of a finished job of this kind, by the job's words alone: the target's size and order out of the 3D command, its address out of the end-of-tile program, the corners, the pictures' entries and the
    /// sampler's out of memory. The programs are not run: the vertex program's work is a corner times one, the pixel program's a texel (what they do is iOS's, and what the phone is asked). The target's memory at the end.
    fn drawn(s: &Snapshot, pipe: &Pipe, len: u64) -> Result<(u64, Vec<u32>), String> {
        let d3 = &s.parts["3D"];
        let (w, h) = (d3[0x104 / 4] + 1, d3[0x100 / 4] + 1);
        let logs = d3[0xf8 / 4] as u64 | (d3[0xfc / 4] as u64) << 32;
        let (lw, lh) = ((logs >> 24 & 0xf) as u32, (logs >> 29 & 0xf) as u32);
        let at = |x: u32, y: u32| -> u64 {
            if logs >> 22 & 1 == 0 { return y as u64 * (d3[0x10c / 4] as u64 + 1) + x as u64 }
            // Bit for bit: x, y, x, y, ... until one has none left.
            let (mut i, mut n) = (0u64, 0);
            for k in 0..16 { if k < lw && k < lh || k < lw && k >= lh { i |= (x as u64 >> k & 1) << n; n += 1 } if k < lh { i |= (y as u64 >> k & 1) << n; n += 1 } }
            i
        };
        let e = rd(s, smelt_cmd::fixed::U_EOR, 2).ok_or("no end-of-tile program")?;
        let va = (0..0x100_0000u64 >> 12).map(|i| 0x80_0000_0000 + (i << 12)).find(|&a| smelt_cmd::size::usc_addr_words(a) == [e[0], e[1]]).ok_or("the end-of-tile program names no address")?;
        let mut out = vec![0u32; (len / 4) as usize];
        // Two draws over one pixel would leave the later one's: here none may.
        let mut seen = vec![false; out.len()];
        let pass = multi::read(&|a, n| rd(s, a, n), STREAM)?.pass;
        for d in &pass.draws {
            let push = d.push.as_ref().ok_or("no push block")?;
            let of = |want: fn(Kind) -> bool| pipe.push.fields.iter().find(|f| want(f.kind)).map(|f| push[f.offset as usize / 4]);
            let t = rd(s, IMAGES + 0x20 * of(|k| matches!(k, Kind::Texture { .. })).ok_or("no texture")? as u64, 8).ok_or("no entry")?;
            let samp = rd(s, crate::vcown::SAMPLER_ARRAYS[0] + 0x10 * of(|k| matches!(k, Kind::Sampler { .. })).ok_or("no sampler")? as u64, 4).ok_or("no sampler's entry")?;
            if samp[1] & 0xffff != 0x4000 { return Err(format!("not the nearest texel, held to the edge: {samp:08x?}")) }
            // In rows, BGRA8.
            if t[0] & 7 != 4 || t[0] >> 15 & 0xfff != 0x0c || t[4] != 0x100 { return Err(format!("another entry: {t:08x?}")) }
            let (tw, th) = ((t[0] >> 27 | (t[1] & 0x1ff) << 5) + 1, (t[1] >> 10 & 0x3fff) + 1);
            let (tva, row) = (t[2] as u64 | (t[3] as u64 & 0xff) << 32, (t[3] >> 14 & 0x3fff) + 1);
            let i = d.index.as_ref().ok_or("no indices")?;
            let n = |k: u32| { let w = rd(s, (i.va + 2 * k as u64) & !3, 1).unwrap()[0]; if (i.va + 2 * k as u64) & 2 == 0 { w & 0xffff } else { w >> 16 } };
            if (i.bits, d.count % 6, d.instances, d.scissor) != (16, 0, 1, Rect { x: 0, y: 0, w, h }) { return Err(format!("another draw: {:?} {:?}", d.count, d.scissor)) }
            for q in 0..d.count / 6 {
                let v: Vec<Vec<f32>> = (0..6).map(|k| rd(s, d.buffers[0].va + 48 * n(d.first + 6 * q + k) as u64, 6).unwrap().iter().map(|w| f32::from_bits(*w)).collect()).collect();
                // Corners 0, 1, 2 and 2, 1, 3: a rectangle.
                let (a, b) = (&v[0], &v[5]);
                if v[1] != v[4] || v[2] != v[3] || (v[1][0], v[1][1], v[2][0], v[2][1]) != (b[0], a[1], a[0], b[1]) { return Err(format!("no rectangle: {v:?}")) }
                let px = |v: &[f32]| ((v[0] + 1.) * w as f32 / 2., (1. - v[1]) * h as f32 / 2.);
                let ((x0, y0), (x1, y1)) = (px(a), px(b));
                for y in 0..h { for x in 0..w {
                    let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
                    if cx < x0 || cx >= x1 || cy < y0 || cy >= y1 { continue }
                    let (tu, tv) = (a[4] + (b[4] - a[4]) * (cx - x0) / (x1 - x0), a[5] + (b[5] - a[5]) * (cy - y0) / (y1 - y0));
                    let (u, v) = (((tu.clamp(0., 1.) * tw as f32) as u32).min(tw - 1), ((tv.clamp(0., 1.) * th as f32) as u32).min(th - 1));
                    let to = at(x, y) as usize;
                    if to >= out.len() { return Err(format!("pixel ({x},{y}) lies behind the target's {len:#x} bytes")) }
                    if std::mem::replace(&mut seen[to], true) { return Err(format!("two draws at ({x},{y})")) }
                    out[to] = rd(s, tva + 4 * (v as u64 * row as u64 + u as u64), 1).ok_or("a texel outside the job")?[0];
                } }
            }
        }
        Ok((va, out))
    }

    fn words(b: &[u8]) -> Vec<u32> { b.as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w)).collect() }

    /// Every chain's order: the rectangles lie apart, inside the target, and there is no smaller target of that order.
    #[test]
    fn every_chain_is_one_picture() {
        let mut most = (0, 0);
        for (w, h, n) in CHAINS {
            let o = Order::of(BGRA8, w, h, n).unwrap_or_else(|e| panic!("{w}x{h}x{n}: {e}"));
            assert!(o.size.0 <= crate::uipass::WIDE.0 && o.size.1 <= crate::uipass::WIDE.1 && o.size.0.is_power_of_two(), "{w}x{h}x{n}: {:?}", o.size);
            assert!(o.target(0x80_0080_0000).check().is_ok() && o.target(0).layout.image_size >= o.bytes, "{w}x{h}x{n}");
            let covered: u64 = o.quads.iter().map(|q| q.size.0 as u64 * q.size.1 as u64).sum();
            assert_eq!(4 * covered, uimips::rows_bytes(w, h, n, 4), "{w}x{h}x{n}");
            // By `place` alone: a picture's texel is the pixel's of the same address.
            let (all, m) = (rows(w, h, n), o.size.0.min(o.size.1.next_power_of_two()).ilog2());
            let (placed, texels) = (words(&uimips::place(&all, w, h, n, 4).unwrap()), words(&all));
            let mut left = placed.iter().filter(|w| **w != 0).count();
            for q in &o.quads { for y in 0..q.size.1 { for x in 0..q.size.0 {
                let (px, py) = (q.to.0 + x, q.to.1 + y);
                assert!(px < o.size.0 && py < o.size.1);
                let i = (0..m).fold(0, |i, k| i | (px >> k & 1) << (2 * k) | (py >> k & 1) << (2 * k + 1)) | (px >> m | py >> m) << (2 * m);
                let from = uimips::rows_bytes(w, h, q.level, 4) as u32 / 4 + (q.from.1 + y) * extent(w, q.level) + q.from.0 + x;
                assert_eq!(placed[i as usize], texels[from as usize], "{w}x{h}x{n}: {q:?}");
                left -= 1;
            } } }
            assert_eq!(left, 0, "{w}x{h}x{n}");
            // The word that tells a dropped job: inside the memory, and zero.
            let k = o.witness().unwrap_or_else(|| panic!("{w}x{h}x{n}: every word is a level's"));
            assert!(k + 4 <= o.target(0).layout.image_size && placed.get(k as usize / 4).is_none_or(|w| *w == 0), "{w}x{h}x{n}");
            most = (most.0.max(o.quads.len()), most.1.max(o.size.1));
        }
        println!("LEVELS: {} chains, at most {} rectangles and {} rows", CHAINS.len(), most.0, most.1);
        for (f, w, h, n, why) in [(115, 104, 32, 3, "levels-format"), (80, 1024, 512, 4, "ui-mipmaps"), (80, 104, 32, 1, "ui-mipmaps")] { assert!(Order::of(f, w, h, n).unwrap_err().contains(why)) }
    }

    /// The finished job of every chain, drawn by its own words: byte for byte what `uimips::place` writes, zeros included. And jobs with a fault, each of which is seen.
    #[test]
    fn the_job_draws_what_place_writes() {
        let Some(l) = lent() else { return println!("SKIP: no PVRSP") };
        let (kicker, _) = kicker_into(&l.pass.dir, region());
        let make = |w, h, n, edit: &dyn Fn(&mut Order, &mut Ui)| -> Result<Vec<u32>, String> {
            let mut order = Order::of(BGRA8, w, h, n).unwrap();
            let mut u = ui(&order, &l.pipe, l.sampler, pictures(&rows(w, h, n), w, h, n)).unwrap();
            edit(&mut order, &mut u);
            let (desc, s, _) = job(&l, &kicker, &order, &u)?;
            let (va, out) = drawn(&s, &l.pipe, desc.layout.image_size)?;
            if va != desc.layout.image { return Err(format!("the job stores at {va:#x}")) }
            Ok(out)
        };
        let right = |w, h, n, out: &[u32]| { let p = words(&uimips::place(&rows(w, h, n), w, h, n, 4).unwrap()); out[..p.len()] == p[..] && out[p.len()..].iter().all(|w| *w == 0) };
        for (w, h, n) in CHAINS {
            let out = make(w, h, n, &|_, _| {}).unwrap_or_else(|e| panic!("{w}x{h}x{n}: {e}"));
            assert!(right(w, h, n, &out), "{w}x{h}x{n}");
        }
        // Faults of the pass.
        let corner = |u: &mut Ui, d: usize, at: usize, by: f32| {
            let b = u.draws[d].buffers[&(Stage::Vertex, 1)].buffer;
            let v = Arc::make_mut(&mut u.buffers[b]);
            for c in 0..4 { let x = f32::from_le_bytes(v[48 * c + at..][..4].try_into().unwrap()); v[48 * c + at..][..4].copy_from_slice(&(x + by).to_le_bytes()) }
        };
        type Edit<'a> = &'a dyn Fn(&mut Order, &mut Ui);
        let faults: [(&str, Edit); 8] = [
            ("a level one texel to the side", &|_, u| corner(u, 1, 16, 1. / 256.)),
            ("a level one texel down", &|_, u| corner(u, 1, 20, 1. / 112.)),
            ("a rectangle one pixel to the side", &|o, u| corner(u, 5, 0, 2. / o.size.0 as f32)),
            ("a rectangle one pixel up", &|o, u| corner(u, 5, 4, 2. / o.size.1 as f32)),
            ("two levels exchanged", &|_, u| u.textures.swap(4, 5)),
            ("a level left out", &|_, u| { u.draws.remove(3); }),
            ("a rectangle left out", &|_, u| u.draws[0].count -= 6),
            ("the linear filter", &|_, u| u.samplers[0].entries.iter_mut().for_each(|e| e[1] |= 0x500)),
        ];
        for (what, edit) in faults { assert!(!make(512, 224, 6, edit).is_ok_and(|out| right(512, 224, 6, &out)), "{what}: not seen") }
        let mut linear = l.sampler;
        linear.entries[0][1] |= 0x500;
        assert!(ui(&Order::of(BGRA8, 104, 32, 3).unwrap(), &l.pipe, linear, textures(104, 32, 3)).unwrap_err().contains("levels-sampler"));
        // Faults of the target: rows, the sides' logarithms, the address.
        let order = Order::of(BGRA8, 512, 224, 6).unwrap();
        let u = ui(&order, &l.pipe, l.sampler, pictures(&rows(512, 224, 6), 512, 224, 6)).unwrap();
        let (desc, s, _) = job(&l, &kicker, &order, &u).unwrap();
        let with = |off: usize, x: u32| { let mut s = s.clone(); s.parts.get_mut("3D").unwrap()[off / 4] ^= x; drawn(&s, &l.pipe, desc.layout.image_size).is_ok_and(|(va, out)| va == desc.layout.image && right(512, 224, 6, &out)) };
        assert!(with(0xf8, 0));
        // The height's logarithm is 9, as the width's. More would leave every pixel where it is, so only less is a fault: 8, and 1 with bit 32 gone.
        assert!(with(0xf8, 1 << 30), "a height of 2^11 has the same order in its first 512 rows");
        for (off, x) in [(0xf8, 1 << 22), (0xf8, 1 << 24), (0xf8, 1 << 29), (0xfc, 1), (0x104, 0x100), (0x100, 0x100)] { assert!(!with(off, x), "3D +{off:#x} ^ {x:#x}: not seen") }
        let mut t = s.clone();
        let (b, k) = t.find(smelt_cmd::fixed::U_EOR, 2).unwrap();
        t.bufs[b].words[k..k + 2].copy_from_slice(&smelt_cmd::size::usc_addr_words(desc.layout.image + 0x1000));
        assert!(drawn(&t, &l.pipe, desc.layout.image_size).is_ok_and(|x| x.0 != desc.layout.image));
    }

    /// The levels where a row has them, each in a buffer of its own, in rows of the full target's 3,120 bytes or of the pass's own (its width to 128 bytes): the same bytes.
    #[test]
    fn the_levels_may_lie_in_landing_buffers() {
        let Some(l) = lent() else { return println!("SKIP: no PVRSP") };
        let (kicker, _) = kicker_into(&l.pass.dir, region());
        for (w, h, n) in [(104, 32, 3), (512, 224, 6), (36, 128, 4), (448, 960, 5)] {
            for own in [false, true] {
                let (order, all) = (Order::of(BGRA8, w, h, n).unwrap(), rows(w, h, n));
                let u = ui(&order, &l.pipe, l.sampler, textures(w, h, n)).unwrap();
                let (mut spans, mut held) = (BTreeMap::new(), vec![]);
                for k in 0..n {
                    let (lw, lh) = (extent(w, k), extent(h, k));
                    let row = if own { (4 * lw).next_multiple_of(128) / 4 } else { 780 };
                    // What lies beside the level in its buffer must not come in.
                    let mut b = vec![0xbad0_bad0u32; (row * lh).next_multiple_of(0x400) as usize];
                    for (y, r) in words(uimips::level_rows(&all, w, h, k, 4).unwrap()).chunks(lw as usize).enumerate() { b[y * row as usize..][..lw as usize].copy_from_slice(r) }
                    let va = smelt_kmd::import::GUEST_WINDOW.0 + k as u64 * 0x100_0000;
                    spans.insert(k as usize, Span { va, size: 4 * b.len() as u64, row, placed: false });
                    held.push(Buf { va, flags: 0x30, words: b });
                }
                let (desc, mut s, _) = job_with(&l, &kicker, &order, &u, spans).unwrap_or_else(|e| panic!("{w}x{h}: {e}"));
                s.bufs.extend(held);
                let out = drawn(&s, &l.pipe, desc.layout.image_size).unwrap().1;
                let p = words(&uimips::place(&all, w, h, n, 4).unwrap());
                assert!(out[..p.len()] == p[..], "{w}x{h}, rows of their own {own}");
            }
        }
    }

    /// The jobs of `pvr/sh/genlevelpic.py` (`SMELT_LEVELPIC` names the folder; `chains.txt`: a line for each, its name, `placed` or `rows`, width, height, levels): each with its texels in it, finished. What must come out is
    /// not written here: the reader reckons it by itself.
    #[test]
    fn jobs_of_the_levels_for_the_phone() {
        let Ok(to) = std::env::var("SMELT_LEVELPIC") else { return println!("SKIP: no SMELT_LEVELPIC") };
        let to = std::path::PathBuf::from(to);
        let l = lent().unwrap();
        let (kicker, _) = kicker_into(&l.pass.dir, region());
        for line in std::fs::read_to_string(to.join("chains.txt")).unwrap().lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            let [name, how, ref n @ ..] = f[..] else { panic!("{line}") };
            let n: Vec<u32> = n.iter().map(|n| n.parse().unwrap()).collect();
            let (w, h, n) = (n[0], n[1], n[2]);
            let order = Order::of(BGRA8, w, h, n).unwrap();
            let all = rows(w, h, n);
            let u = ui(&order, &l.pipe, l.sampler, pictures(&all, w, h, n)).unwrap();
            let (mut desc, mut s, mut ta) = job(&l, &kicker, &order, &u).unwrap();
            let plain = match how { "placed" => false, "rows" => true, x => panic!("{x}") };
            if plain {
                // The same job into rows: two words of the 3D command, and nothing else.
                let d3 = s.parts.get_mut("3D").unwrap();
                (d3[0xf8 / 4], d3[0xfc / 4]) = (d3[0xf8 / 4] & !(0xff << 24 | 1 << 22), 0);
                (desc, ta) = known(&kicker, &s, order.size, true).unwrap_or_else(|e| panic!("{name}: {e}"));
            }
            assert_eq!(known(&kicker, &s, order.size, plain).unwrap().1, ta, "{name}");
            assert!(known(&kicker, &s, order.size, !plain).is_err(), "{name}: it says which of the two it is");
            let out = drawn(&s, &l.pipe, desc.layout.image_size).unwrap().1;
            let dir = to.join("jobs").join(name);
            std::fs::create_dir_all(&dir).unwrap();
            s.save_tri(&dir).unwrap();
            std::fs::write(dir.join("size.txt"), format!("{} {} {how} {}\n", order.size.0, order.size.1, if plain { 4 * order.size.0 as u64 * order.size.1 as u64 } else { order.bytes })).unwrap();
            // For the reader's own test: what the job's words say.
            std::fs::write(dir.join("words.bin"), out.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
            println!("LEVELPIC {name}: {how}, {w}x{h} with {n} levels: a target of {}x{}, {} rectangles in {} draws, {:#x} bytes", order.size.0, order.size.1, order.quads.len(), u.draws.len(), desc.layout.image_size);
        }
    }
}
