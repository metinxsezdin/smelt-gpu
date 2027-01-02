//! A job kept for the next pass like it (SHARED-TARGETS.md, "The kept job"): the words as they were laid out, and for a pass that differs only in what moves nothing the ones that say something
//! else, written where they stand. For now a proof and a measurement on the Mac: nothing calls it when passes are drawn.
//!
//! The rule: a patched job is, word for word, the one [`build_beside`] makes of the same pass; and what cannot be patched is refused, for a job built anew, never written half. After an error the
//! kept job is of no use.

use super::*;

/// A job, and where its blocks' words lie in its memory.
pub struct Kept {
    pub job: Job,
    /// The pass it is of, now.
    ui: Ui,
    outside: Outside,
    /// The programs' stamp when it was laid out.
    stamp: u64,
    which: Vec<usize>,
    /// Of each block: the buffer of the job's memory, and its first word there.
    places: Vec<(usize, usize)>,
    /// The entries of the images, and of the samplers by array and element.
    images: (usize, usize),
    elements: [BTreeMap<u32, [u32; 4]>; 3],
    zero_pages: Vec<u64>,
    /// What the last patch wrote.
    wrote: Vec<(usize, usize)>,
    /// Where the last patch changed the job's memory: addresses and words.
    changed: Vec<(u64, u32)>,
}

fn other(what: &str) -> String { format!("another layout: {what}") }

impl Kept {
    /// `job` is `build_beside`'s of `ui`.
    pub fn new(job: Job, pipes: &Pipes, ui: &Ui, outside: &Outside) -> Result<Kept, String> {
        if ui.draws.is_empty() { return Err(other("no draw")) }
        if ui.depth.is_some() || ui.draws.iter().any(|d| matches!(d.topology, Topology::Lines | Topology::Points)) || crate::uivert::page(ui)?.is_some() {
            return Err(other("depth, lines, points or a page of the vertices' own"));
        }
        // Each draw's pipeline in the stream, by the pass's number of it.
        let mut which = vec![usize::MAX; ui.pipes.len()];
        for (d, l) in ui.draws.iter().zip(&job.pass.draws) { which[d.pipe] = l.pipe }
        let place = |va: u64, n: usize| {
            let i = job.snap.bufs.partition_point(|b| b.va <= va).checked_sub(1)?;
            let at = ((va - job.snap.bufs[i].va) / 4) as usize;
            (at + n <= job.snap.bufs[i].words.len()).then_some((i, at))
        };
        let places = job.built.blocks.iter().map(|b| place(b.va, b.words.len())).collect::<Option<Vec<_>>>().ok_or_else(|| other("a block in two buffers"))?;
        let images = place(IMAGES + 0x20 * IMAGE_FIRST as u64, 8 * ui.textures.len()).ok_or_else(|| other("the images"))?;
        let Drawn { elements, zero_pages, .. } = drawn(ui, outside, &job.buffers, None, &which)?;
        Ok(Kept { ui: ui.clone(), outside: outside.places(), stamp: pipes.programs.stamp, which, places, images, elements, zero_pages, wrote: Vec::new(), changed: Vec::new(), job })
    }

    /// Makes it the job of `ui`. After an error it is of no more use. `data`: also what the pass's buffers hold; without it they are as they were, and only their addresses count.
    pub fn patch(&mut self, pipes: &Pipes, ui: &Ui, outside: &Outside, data: bool) -> Result<(), String> {
        // What it writes is told by whoever keeps it (`uikeep`), not by the job that is being made on this thread.
        uipool::copied(|| self.patched(pipes, ui, outside, data))
    }

    fn patched(&mut self, pipes: &Pipes, ui: &Ui, outside: &Outside, data: bool) -> Result<(), String> {
        self.changed.clear();
        let was = &self.ui;
        if self.stamp != pipes.programs.stamp { return Err(other("the programs")) }
        // The pass's own size is in no word of a job but by the target it takes.
        let target = outside.target(ui);
        if (self.outside.target(was), was.format, was.load, was.undefined, was.depth.is_some()) != (target, ui.format, ui.load, ui.undefined, ui.depth.is_some()) { return Err(other("another target, or what becomes of it")) }
        let many = |u: &Ui| [u.pipes.len(), u.draws.len(), u.buffers.len(), u.textures.len(), u.samplers.len()];
        if let Some(i) = many(was).iter().zip(many(ui)).position(|(a, b)| *a != b) { return Err(other(["pipelines", "draws", "buffers", "textures", "samplers"][i]) + ", another number of them") }
        // The same compile, or one that says the same.
        if was.pipes.iter().zip(&ui.pipes).any(|(a, b)| a.own.is_some() || b.own.is_some() || a.vert.is_some() || b.vert.is_some() || a.colour0 != b.colour0 || a.planes != b.planes || a.compiled.pipeline != b.compiled.pipeline || a.push != b.push) {
            return Err(other("another pipeline"));
        }
        for (a, b) in was.draws.iter().zip(&ui.draws) {
            if a.pipe != b.pipe || !a.textures.keys().eq(b.textures.keys()) || !a.buffers.keys().eq(b.buffers.keys()) || !a.samplers.keys().eq(b.samplers.keys()) { return Err(other("another draw")) }
        }
        // A pass's limits, as they are for one built anew.
        let triangles = triangles(&ui.draws);
        if triangles > pipes.triangles.min(MAX_TRIANGLES_PER_PASS) { return Err(other("many triangles")) }
        if let Some((class, why)) = over(&ui.draws, scissors_most(target, ui.format)) { return Err(format!("refused: {class}: {why}")) }

        // Buffers of the same length lie where they lay. With others, all that goes through the job is laid anew, and what names it follows.
        let through = |i: usize, o: &Outside| !o.textures.contains_key(&i);
        let given = |i: usize, o: &Outside| !o.buffers.contains_key(&i);
        let moves = (0..ui.buffers.len()).any(|i| given(i, outside) != given(i, &self.outside) || given(i, outside) && was.buffers[i].len() != ui.buffers[i].len())
            || (0..ui.textures.len()).any(|i| through(i, outside) != through(i, &self.outside) || through(i, outside) && room(&was.textures[i]) != room(&ui.textures[i]));
        if moves {
            if !data { return Err(other("other lengths, and nothing to lay there")) }
            self.lay(ui, outside)?;
        }
        for (&i, b) in &outside.buffers { self.job.buffers[i] = b.0 }
        let was = &self.ui;

        let (mut images, mut seconds) = (Vec::with_capacity(8 * ui.textures.len()), Vec::new());
        for (i, t) in ui.textures.iter().enumerate() {
            let o = outside.textures.get(&i);
            if t.format == ASTC || was.textures[i].format == ASTC || (t.format == TWO_PLANES) != (was.textures[i].format == TWO_PLANES) { return Err(other("a texture of another kind")) }
            let va = o.map_or(self.job.textures[i], |o| o.va);
            images.extend(image(t, va, o)?);
            if t.format == TWO_PLANES { seconds.push((i, planes(t, va, o)?[1])) }
        }
        let Drawn { draws, elements, zero_pages, .. } = drawn(ui, outside, &self.job.buffers, None, &self.which)?;
        if zero_pages != self.zero_pages || elements.iter().zip(&self.elements).any(|(a, b)| !a.keys().eq(b.keys())) { return Err(other("other samplers")) }

        self.wrote.clear();
        multi::patch(&mut self.job.built, &self.job.pass, &draws, &mut self.wrote)?;
        for &(b, at) in &self.wrote {
            let (i, from) = self.places[b];
            let Some((w, _)) = self.job.built.blocks[b].words[at] else { return Err(other("a word that is none")) };
            let buf = &mut self.job.snap.bufs[i];
            buf.words[from + at] = w;
            self.changed.push((buf.va + 4 * (from + at) as u64, 1));
        }
        let (i, at) = self.images;
        let buf = &mut self.job.snap.bufs[i];
        for (k, (old, new)) in buf.words[at..at + images.len()].chunks_mut(8).zip(images.chunks(8)).enumerate() {
            if old != new { old.copy_from_slice(new); self.changed.push((buf.va + 4 * (at + 8 * k) as u64, new.len() as u32)) }
        }
        // At the same elements as when it was made, for each texture is of the kind it was: their page is there, and the program's word names it.
        for (i, e) in &seconds {
            let va = PLANES + 0x20 * (i + IMAGE_FIRST) as u64;
            put(&mut self.job.snap, va, e, "second plane's entry")?;
            self.changed.push((va, e.len() as u32));
        }
        for (a, (new, old)) in elements.iter().zip(&self.elements).enumerate() {
            for (&e, w) in new.iter().filter(|(e, w)| old.get(e) != Some(w)) {
                if *w == [0; 4] { return Err(other("an empty sampler entry")) }
                put(&mut self.job.snap, SAMPLER_ARRAYS[a] + 0x10 * e as u64, w, "sampler entry")?;
                self.changed.push((SAMPLER_ARRAYS[a] + 0x10 * e as u64, 4));
            }
        }
        if was.clear != ui.clear {
            // The clear values lie behind the term block (`pass_words`); a pass that loads, and one nobody clears, has none of its own.
            let va = self.job.built.term + 4 * (self.job.built.count_word as u64 + 2);
            let (_, w) = self.job.fixed.iter_mut().find(|f| f.0 == va && f.1.len() == 4 && !ui.load && !ui.undefined && ui.format != RGBA8).ok_or_else(|| other("another clear colour, and no place for it"))?;
            for (i, x) in ui.clear.iter().take(if ui.format == RGBA16F { 2 } else { 1 }).enumerate() { w[*CLEAR_AT.get(self.job.colour0 as usize + i).ok_or_else(|| other("a clear at another tile word"))?] = *x }
            put(&mut self.job.snap, va, &*w, "clear values")?;
            self.changed.push((va, w.len() as u32));
        }
        if data && !moves {
            let began = std::time::Instant::now();
            for (i, (b, &va)) in ui.buffers.iter().zip(&self.job.buffers).enumerate() {
                // The very bytes that lie there.
                if given(i, outside) && !Arc::ptr_eq(b, &was.buffers[i]) { fill(&mut self.job.snap, va, b, &mut self.changed)? }
            }
            for (i, t) in ui.textures.iter().enumerate() {
                if !through(i, outside) { continue }
                let va = self.job.textures[i];
                if t.format == TWO_PLANES {
                    // As `laid_planes` lays them, without that copy: what lies between the two is zero and stays.
                    let (first, second) = t.bytes.split_at(t.width as usize * t.height as usize);
                    fill(&mut self.job.snap, va, first, &mut self.changed)?;
                    fill(&mut self.job.snap, va + second_plane(t), second, &mut self.changed)?;
                } else {
                    fill(&mut self.job.snap, va, &texels(t)?, &mut self.changed)?
                }
            }
            uipool::data(began);
        }
        self.elements = elements;
        self.job.textures = ui.textures.iter().enumerate().map(|(i, _)| outside.textures.get(&i).map_or(self.job.textures[i], |o| o.va)).collect();
        self.job.pass.draws = draws;
        // The pipelines are the same: what is large of them is not copied.
        (self.ui.width, self.ui.height, self.ui.clear) = (ui.width, ui.height, ui.clear);
        self.ui.draws.clone_from(&ui.draws);
        // Those whose bytes lie in the job: by them the next patch knows what need not be looked at.
        if data { self.ui.buffers.clone_from(&ui.buffers) }
        self.ui.textures.clone_from(&ui.textures);
        self.ui.samplers.clone_from(&ui.samplers);
        self.outside = outside.places();
        Ok(())
    }

    /// Its memory, to be sent; the rest stays here. It must come back (`job.snap`) before the next patch.
    pub fn lend(&mut self) -> Job {
        Job { snap: std::mem::take(&mut self.job.snap), pass: multi::Pass { pipes: vec![], draws: vec![], width: 0, height: 0, samples: 1, pass_words: vec![], prologue: None }, built: Default::default(),
            ours: vec![], fixed: vec![], colour0: self.job.colour0, buffers: vec![], textures: vec![] }
    }

    /// What of the whole check goes by where the pass's pictures lie: apart from each other, from the job's memory, and from what the GPU alone uses (`hidden`) and the target. `check_beside` asks the same.
    pub fn apart(&self, desc: &Desc, hidden: &[(u64, u64)]) -> Result<(), String> {
        let no = |e: String| format!("refused: ui-check: {e}");
        let spans = self.outside.spans();
        let target = (desc.layout.image, desc.layout.image_size);
        let meets = |a: (u64, u64), b: (u64, u64)| a.0 < b.0 + b.1 && b.0 < a.0 + a.1;
        if let Some(e) = crate::pvrexec::lost(desc, &self.job.snap, &spans) { return Err(no(e)) }
        for (i, p) in spans.iter().enumerate() {
            if hidden.iter().chain([&target]).chain(&spans[i + 1..]).chain(&self.job.ours).any(|h| meets(*p, *h)) { return Err(no(format!("the picture {:#x}+{:#x} lies over something else", p.0, p.1))) }
        }
        if let Some(o) = self.job.ours.iter().find(|o| hidden.iter().chain([&target]).any(|h| meets(**o, *h))) { return Err(no(format!("our buffer {:#x}+{:#x} lies over the GPU's", o.0, o.1))) }
        Ok(())
    }

    /// Lays what of `ui` goes through the job as `build_beside` does, in place of what lay there.
    fn lay(&mut self, ui: &Ui, outside: &Outside) -> Result<(), String> {
        let began = std::time::Instant::now();
        let mut mem = Memory { at: DATA_VA, bufs: Vec::new() };
        let buffers = mem.buffers(ui, outside)?;
        let mut textures = Vec::new();
        for (i, t) in ui.textures.iter().enumerate() {
            textures.push(match outside.textures.get(&i) {
                Some(o) => o.va,
                None if t.format == ASTC => return Err(other("a texture of another kind")),
                None => {
                    image(t, DATA_VA, None)?;
                    mem.put(&texels(t)?)?
                }
            });
        }
        uipool::data(began);
        let there = |va: u64| (DATA_VA..DATA_END).contains(&va);
        let bufs = &mut self.job.snap.bufs;
        let (from, to) = (bufs.partition_point(|b| b.va < DATA_VA), bufs.partition_point(|b| b.va < DATA_END));
        let (old, new) = (to - from, mem.bufs.len());
        let spans: Vec<_> = mem.bufs.iter().map(|b| (b.va, 4 * b.words.len() as u64)).collect();
        self.changed.extend(mem.bufs.iter().map(|b| (b.va, b.words.len() as u32)));
        bufs.splice(from..to, mem.bufs).for_each(drop);
        // The buffers behind them have other numbers now.
        for i in self.places.iter_mut().chain([&mut self.images]).map(|p| &mut p.0).filter(|i| **i >= to) { *i = *i - old + new }
        let ours = &mut self.job.ours;
        let at = ours.partition_point(|o| o.0 < DATA_VA);
        ours.retain(|o| !there(o.0));
        ours.splice(at..at, spans).for_each(drop);
        (self.job.buffers, self.job.textures) = (buffers, textures);
        Ok(())
    }

    /// Where the last patch changed the job's memory, each word at least once.
    pub fn changed(&mut self) -> Vec<(u64, u32)> { std::mem::take(&mut self.changed) }

    /// How many words the last patch changed of the stream, the constants and the PDS data.
    pub fn wrote(&self) -> usize { self.wrote.len() }
}

/// The room that a texture's texels take in the job, and the order they lie in: rows by their number of bytes alone, a chain by its sides and its format too (`uimips`). Two chains with as many bytes of rows
/// may need another room.
fn room(t: &Texture) -> (usize, u32, Option<(u32, u32, u32)>) {
    (t.bytes.len(), t.levels, (t.levels > 1).then_some((t.width, t.height, t.format)))
}

/// Words compared at once: as many as a slot writes at once.
const PIECE: usize = 64;

/// One more range of a buffer whose ranges begin at `from` in the list, or its last one longer: a range over two buffers would be found in neither.
fn tell(changed: &mut Vec<(u64, u32)>, from: usize, va: u64, n: usize) {
    if n == 0 { return }
    match changed[from..].last_mut() {
        Some(l) if l.0 + 4 * l.1 as u64 == va => l.1 += n as u32,
        _ => changed.push((va, n as u32)),
    }
}

/// `bytes` at `va`, as [`Memory::put`] laid them: over as many buffers as they need, and a word that they do not fill ends with zeros. Only what differs is written, and
/// told to `changed`, in pieces of [`PIECE`] words: most of a pass's bytes are those of the pass before, and a slot then need not look at them again.
fn fill(s: &mut Snapshot, va: u64, bytes: &[u8], changed: &mut Vec<(u64, u32)>) -> Result<(), String> {
    let mut done = 0;
    while done < bytes.len() {
        let (at, from) = (va + done as u64, changed.len());
        let b = s.bufs.partition_point(|b| b.va <= at).checked_sub(1).map(|i| &mut s.bufs[i]).ok_or_else(|| other("a buffer's place"))?;
        let words = b.words.get_mut(((at - b.va) / 4) as usize..).filter(|w| !w.is_empty()).ok_or_else(|| other("a buffer's place"))?;
        let n = (4 * words.len()).min(bytes.len() - done);
        let (whole, rest) = bytes[done..done + n].as_chunks::<4>();
        if cfg!(target_endian = "little") {
            // A full-screen picture of a pass by copies is 5.4 MB, and one word after the other took twice as long as the making of the whole job (cpu1).
            // SAFETY: as many words lie there, and any four bytes are one in the machine's own order.
            let there = unsafe { std::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), 4 * whole.len()) };
            for (k, (old, new)) in there.chunks_mut(4 * PIECE).zip(whole.as_flattened().chunks(4 * PIECE)).enumerate() {
                if old != new { old.copy_from_slice(new); tell(changed, from, at + (4 * PIECE * k) as u64, new.len() / 4) }
            }
        } else {
            words.iter_mut().zip(whole).for_each(|(w, c)| *w = u32::from_le_bytes(*c));
            tell(changed, from, at, whole.len());
        }
        if !rest.is_empty() {
            let mut w = [0; 4];
            w[..rest.len()].copy_from_slice(rest);
            words[whole.len()] = u32::from_le_bytes(w);
            tell(changed, from, at + 4 * whole.len() as u64, 1);
        }
        done += n;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::uipass::tests::recorded;
    use crate::uisession::TestMaker;
    use std::time::{Duration, Instant};

    /// Every texture of one level another driver's, as in a turn.
    pub(crate) fn outside(ui: &Ui, first: u64) -> Outside {
        let (mut at, mut o) = (first, Outside::default());
        for (i, t) in ui.textures.iter().enumerate().filter(|t| t.1.levels == 1 && t.1.format != ASTC && t.1.format != TWO_PLANES) {
            let size = (t.width as u64 * t.height as u64 * texel_bytes(t.format).unwrap() as u64).next_multiple_of(0x1000);
            o.textures.insert(i, Span { va: at, size, row: t.width, placed: false });
            at += size;
        }
        o
    }

    /// Numbers that are the same in every run.
    pub(crate) struct Dice(pub(crate) u64);
    impl Dice {
        pub(crate) fn of(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }
    }

    /// The recorded passes, each buffer with room behind it as iOS's rings have: a grab ends where its pass stops reading.
    pub(crate) fn roomy() -> Option<(std::path::PathBuf, IosBase, Pipes, Vec<(String, Ui)>)> {
        let (dir, base, pipes, mut passes) = recorded()?;
        for b in passes.iter_mut().flat_map(|p| &mut p.1.buffers) {
            let mut v = (**b).clone();
            v.resize(v.len() + 0x1000, 0);
            *b = Arc::new(v);
        }
        Some((dir, base, pipes, passes))
    }

    /// A pass of the same form, with other places in its buffers, other bytes in them, other textures, counts, scissors and viewports: `what` says which, a bit each.
    pub(crate) fn like(ui: &Ui, what: u64, dice: &mut Dice) -> Ui {
        let mut n = ui.clone();
        if what & 1 != 0 {
            for b in &mut n.buffers {
                let mut v = (**b).clone();
                for _ in 0..64 { let i = dice.of(v.len() as u64) as usize; v[i] ^= 1 << dice.of(8) }
                *b = Arc::new(v);
            }
            // Not the indices: they must stay in the vertices.
            for d in &ui.draws { if let Some((b, bits)) = d.index {
                let r = b.offset as usize..b.offset as usize + d.count as usize * bits as usize / 8;
                let mut v = (*n.buffers[b.buffer]).clone();
                v[r.clone()].copy_from_slice(&ui.buffers[b.buffer][r]);
                n.buffers[b.buffer] = Arc::new(v);
            } }
        }
        if what & 64 != 0 {
            // As a ring goes on: everything a little further in every buffer, where there is room behind it.
            const ON: usize = 0x100;
            for b in &mut n.buffers {
                let mut v = vec![0; b.len()];
                if let Some(m) = b.len().checked_sub(ON) { v[ON..].copy_from_slice(&b[..m]) }
                *b = Arc::new(v);
            }
            for d in &mut n.draws { for b in d.buffers.values_mut().chain(d.index.as_mut().map(|i| &mut i.0)) { b.offset += ON as u64 } }
        }
        if what & 128 != 0 && !n.load && !n.undefined { n.clear = [dice.of(1 << 32) as u32, 0] }
        if what & 256 != 0 {
            for b in &mut n.buffers {
                let mut v = (**b).clone();
                v.resize(v.len() + 4 * dice.of(0x800) as usize, 0);
                *b = Arc::new(v);
            }
        }
        let (cut, size, less) = (1 + dice.of(3) as u32, (n.width.max(9) - dice.of(8) as u32, n.height.max(9) - dice.of(8) as u32), dice.of(2) as u32);
        for d in &mut n.draws {
            if what & 2 != 0 { for (_, b) in d.buffers.iter_mut().filter(|b| b.0.0 == Stage::Fragment) { let l = ui.buffers[b.buffer].len() as u64; if b.offset + 0x400 < l { b.offset += 0x10 } } }
            if what & 4 != 0 && d.scissor.w > cut { d.scissor.w -= cut }
            if what & 8 != 0 { d.viewport = size }
            if what & 16 != 0 && d.topology == Topology::Triangles && d.count > 3 * less { d.count -= 3 * less }
        }
        if what & 32 != 0 {
            for t in n.textures.iter_mut().filter(|t| t.levels == 1 && t.format != ASTC) {
                (t.width, t.height) = (t.height, t.width);
                t.word ^= 1;
            }
        }
        n
    }

    /// What is filled is what the bytes say, over two buffers and with a word not full at the end; and every word that changed is told, in ranges that each lie in one buffer.
    #[test]
    fn what_a_fill_changes_is_told() {
        let (mut dice, va) = (Dice(99), DATA_VA + 0x3000);
        let buf = |va, n| Buf { va, flags: FLAGS, words: vec![0u32; n] };
        let mut s = Snapshot { parts: Default::default(), bufs: vec![buf(va, 0x400), buf(va + 0x1000, 0x400)] };
        let mut bytes = vec![0u8; 0x1ffd];
        for round in 0..200 {
            let was = s.clone();
            // All of it, then a few bytes, those around the seam among them; and nothing.
            match round % 4 { 0 => bytes.iter_mut().for_each(|b| *b = dice.of(256) as u8), 1 => bytes[0xffc + dice.of(8) as usize] ^= 1 + dice.of(255) as u8, 2 => for _ in 0..3 { let i = dice.of(0x1ffd) as usize; bytes[i] ^= 0x55 }, _ => () }
            let mut told = Vec::new();
            fill(&mut s, va, &bytes, &mut told).unwrap();
            let there: Vec<u8> = s.bufs.iter().flat_map(|b| b.words.iter().flat_map(|w| w.to_le_bytes())).collect();
            assert!(there[..bytes.len()] == bytes[..] && there[bytes.len()..].iter().all(|b| *b == 0), "round {round}");
            assert!(told.iter().all(|&(a, n)| s.find(a, n as usize).is_some()), "round {round}: {told:x?}");
            for (x, y) in s.bufs.iter().zip(&was.bufs) { for (i, _) in x.words.iter().zip(&y.words).enumerate().filter(|(_, (a, b))| a != b) {
                let at = x.va + 4 * i as u64;
                assert!(told.iter().any(|&(a, n)| (a..a + 4 * n as u64).contains(&at)), "round {round}: {at:#x} is not told");
            } }
            // The last word is not full: it alone is told each time.
            if round % 4 == 3 { assert_eq!(told.iter().map(|t| t.1).sum::<u32>(), 1) }
        }
    }

    /// A patched job is the one built anew, in every word of its memory and in everything it says of itself, and passes the whole check; for the recorded passes that are each other's like, and for
    /// each with other places, bytes, textures, counts, scissors and viewports. What cannot be patched is refused, and says why.
    #[test]
    fn a_patched_job_is_the_one_built_anew() {
        let Some((dir, base, pipes, passes)) = roomy() else { return println!("SKIP: no pm4 or grabs") };
        let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, crate::uipass::tests::region());
        let anew = |ui: &Ui, o: &Outside| build_beside(&base, &pipes, ui, None, o);
        let mut n = 0;
        let mut why: BTreeMap<String, usize> = BTreeMap::new();
        let mut same = |name: &str, k: &mut Kept, ui: &Ui, o: &Outside| -> bool {
            let fresh = anew(ui, o);
            match (k.patch(&pipes, ui, o, true), &fresh) {
                (Err(e), _) => { *why.entry(e.split(": ").take(if e.starts_with("refused") { 2 } else { 4 }).filter(|x| !x.starts_with("draw ")).collect::<Vec<_>>().join(": ")).or_default() += 1; false }
                (Ok(()), Err(e)) => panic!("{name}: patched, and not to be built: {e}"),
                (Ok(()), Ok(f)) => {
                    let j = &k.job;
                    for (a, b) in j.snap.bufs.iter().zip(&f.snap.bufs) {
                        if let Some(i) = a.words.iter().zip(&b.words).position(|(x, y)| x != y) { panic!("{name}: {:#x} is {:08x}, anew {:08x}", a.va + 4 * i as u64, a.words[i], b.words[i]) }
                    }
                    assert!(j.snap.bufs == f.snap.bufs && j.snap.parts == f.snap.parts, "{name}: memory");
                    assert!(j.pass == f.pass && j.built == f.built && j.fixed == f.fixed, "{name}: what it says of itself");
                    assert_eq!((&j.ours, &j.buffers, &j.textures, j.colour0), (&f.ours, &f.buffers, &f.textures, f.colour0), "{name}");
                    let to = o.target(ui);
                    let (desc, x) = kicker.on(to, target_format(ui.format).unwrap()).finish_as(to, &j.snap, ui.load).map_err(|e| format!("{e:?}")).unwrap();
                    check_beside(&base, &x, j, ui, &pipes, &desc, &crate::pvrexec::reserved(&desc), o).unwrap_or_else(|e| panic!("{name}: {e}"));
                    n += 1;
                    true
                }
            }
        };
        let (mut dice, mut pairs, mut tried) = (Dice(0x9e37_79b9_7f4a_7c15), (0, 0), 0);
        for (i, (name, ui)) in passes.iter().enumerate() {
            let o = outside(ui, 0x80_4000_0000);
            let keep = |ui: &Ui, o: &Outside| anew(ui, o).and_then(|j| Kept::new(j, &pipes, ui, o));
            let Ok(mut k) = keep(ui, &o) else { continue };
            // One after the other into the same kept job: also from a patched one to the next, and back.
            for what in [1, 2, 4, 8, 16, 32, 63, 0, 64, 128, 256, 511, 1 + dice.of(511), 1 + dice.of(511), 0] {
                let l = like(ui, what, &mut dice);
                let lo = outside(&l, 0x80_4000_0000 + (dice.of(16) << 16));
                tried += 1;
                if !same(name, &mut k, &l, &lo) { k = keep(ui, &o).unwrap() }
            }
            // The next recorded one like it.
            if let Some((other, next)) = passes[i + 1..].iter().find(|p| p.1.draws.len() == ui.draws.len() && p.1.pipes.len() == ui.pipes.len() && p.1.draws.iter().zip(&ui.draws).all(|(a, b)| (a.pipe, a.topology) == (b.pipe, b.topology))
                && p.1.pipes.iter().zip(&ui.pipes).all(|(a, b)| a.compiled.pipeline == b.compiled.pipeline && a.push == b.push)) {
                pairs.0 += 1;
                pairs.1 += same(&format!("{name} to {other}"), &mut k, next, &outside(next, 0x80_4000_0000)) as u32;
            }
        }
        println!("KEPT {n} patched jobs are the ones built anew, of {tried} made alike and {} of {} recorded pairs; not patched: {why:?}", pairs.1, pairs.0);
        assert!(n > 1000);
    }

    /// A texture of two planes, which iOS's largest passes have (picture1d: 163 of a picture's 192 draws): a kept job has both its entries and both its planes as one made anew has them, with other bytes, other
    /// sides at the same length, another length, other places and counts beside it; and a picture in place of the two, or two in place of a picture, is refused.
    #[test]
    fn a_patched_job_has_both_planes() {
        let Some((dir, base, _, passes)) = roomy() else { return println!("SKIP: no pm4 or grabs") };
        let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, crate::uipass::tests::region());
        let (mut dice, mut n, mut took, mut largest) = (Dice(0x2b1a_0c5d_7e6f_9081), 0, 0, 0);
        // Those with the most draws first.
        let mut order: Vec<_> = passes.iter().collect();
        order.sort_by_key(|p| std::cmp::Reverse(p.1.draws.len()));
        for (name, ui) in order {
            if took == 12 { break }
            let Some(ti) = crate::uipass::tests::sampled(ui) else { continue };
            // Programs of their own, for each pass has its pipelines changed.
            let (.., mut pipes, _) = recorded().unwrap();
            let mut ui = ui.clone();
            let mut two = |ui: &Ui, (w, h): (u32, u32)| {
                let mut u = ui.clone();
                u.textures[ti] = crate::uipass::tests::two_planes(u.textures[ti].word, w, h, dice.of(100));
                u
            };
            crate::uipass::tests::for_two_planes(&mut pipes, &mut ui, ti);
            let o = |u: &Ui| outside(u, 0x80_4000_0000);
            let first = two(&ui, (352, 351));
            let build = |u: &Ui| build_beside(&base, &pipes, u, None, &o(u)).unwrap_or_else(|e| panic!("{name}: {e}"));
            let mut k = Kept::new(build(&first), &pipes, &first, &o(&first)).unwrap();
            let moved = like(&two(&ui, (352, 351)), 1 | 2 | 4 | 8 | 64, &mut Dice(7));
            for (what, u) in [("other bytes", two(&ui, (352, 351))), ("other sides", two(&ui, (351, 352))), ("a larger one", two(&ui, (400, 353))), ("an odd one", two(&ui, (33, 35))), ("other places", moved), ("back", first.clone())] {
                let f = build(&u);
                if let Err(e) = k.patch(&pipes, &u, &o(&u), true) { panic!("{name}, {what}: {e}") }
                let j = &k.job;
                assert!(j.snap.bufs == f.snap.bufs && j.snap.parts == f.snap.parts, "{name}, {what}: memory");
                assert!((&j.ours, &j.buffers, &j.textures) == (&f.ours, &f.buffers, &f.textures) && j.pass == f.pass && j.built == f.built && j.fixed == f.fixed, "{name}, {what}: what it says of itself");
                let to = o(&u).target(&u);
                let (desc, x) = kicker.on(to, target_format(u.format).unwrap()).finish_as(to, &j.snap, u.load).map_err(|e| format!("{e:?}")).unwrap();
                check_beside(&base, &x, j, &u, &pipes, &desc, &crate::pvrexec::reserved(&desc), &o(&u)).unwrap_or_else(|e| panic!("{name}, {what}: {e}"));
                n += 1;
            }
            // Of another kind.
            for (a, b) in [(&first, &ui), (&ui, &first)] {
                let mut k = Kept::new(build(a), &pipes, a, &o(a)).unwrap();
                assert!(k.patch(&pipes, b, &o(b), true).is_err_and(|e| e.starts_with("another layout")), "{name}");
            }
            // `SMELT_BENCH`: what the largest costs, its bytes included.
            if took == 0 && std::env::var_os("SMELT_BENCH").is_some() {
                let mut maker = TestMaker::new(&base);
                let (a, b) = (two(&ui, (1280, 720)), two(&ui, (1280, 720)));
                let mut k = Kept::new(build(&a), &pipes, &a, &o(&a)).unwrap();
                let mut us = [vec![], vec![]];
                for i in 0..400 {
                    let u = [&a, &b][i % 2];
                    let at = Instant::now();
                    k.patch(&pipes, u, &o(u), true).unwrap();
                    us[0].push(at.elapsed().as_nanos() as u64 / 1000);
                    let at = Instant::now();
                    let m = maker.anew(&base, &kicker, &pipes, u, None, &o(u)).unwrap();
                    us[1].push(at.elapsed().as_nanos() as u64 / 1000);
                    maker.done(m.job.snap);
                }
                us.iter_mut().for_each(|v| v.sort());
                println!("BENCH two planes of 1280x720, {} draws: patched {} us, made anew {} us, medians", ui.draws.len(), us[0][200], us[1][200]);
            }
            (took, largest) = (took + 1, largest.max(ui.draws.len()));
        }
        println!("KEPT {n} patched jobs with two planes are the ones built anew, of {took} passes, the largest of {largest} draws");
        assert!(took == 12 && largest >= 8, "{took} passes, {largest} draws");
    }

    /// Textures of several levels that go through the job, as by copies: a kept job has them placed as one made anew has them, when other bytes come at the same length (cpu1, 2026-12-25: a patch laid the rows over
    /// the placed texels, and the proof found it), and when a chain of other sides or another format has the same number of bytes, which lie in another order or need another room.
    #[test]
    fn a_patched_job_has_its_chains_placed() {
        let Some((dir, base, pipes, passes)) = roomy() else { return println!("SKIP: no pm4 or grabs") };
        let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, crate::uipass::tests::region());
        let mut dice = Dice(0x7a11_0f1e_1d2c_3b4a);
        // Width, height, levels, format. The first two have as many bytes and another room; the third the room of the second in another order; the last two as many bytes in two formats.
        let chains = [(20, 48, 2, 80u32), (30, 32, 2, 80), (32, 30, 2, 80), (64, 32, 2, 80), (32, 32, 2, 115)];
        let bytes = |c: (u32, u32, u32, u32)| uimips::rows_bytes(c.0, c.1, c.2, texel_bytes(c.3).unwrap());
        assert!(bytes(chains[0]) == bytes(chains[1]) && bytes(chains[1]) == bytes(chains[2]) && bytes(chains[3]) == bytes(chains[4]));
        let room = |c: (u32, u32, u32, u32)| *uimips::offsets(c.0, c.1, c.2, texel_bytes(c.3).unwrap()).last().unwrap();
        assert!(room(chains[0]) != room(chains[1]) && room(chains[1]) == room(chains[2]) && room(chains[3]) == room(chains[4]));
        let (mut n, mut wrong) = (0, BTreeMap::<&str, usize>::new());
        for (name, ui) in &passes {
            let which: Vec<usize> = (0..ui.textures.len()).filter(|&i| ui.textures[i].levels == 1 && ui.textures[i].format == 80).collect();
            if which.is_empty() || ui.draws.is_empty() { continue }
            let mut with = |c: (u32, u32, u32, u32)| {
                let mut u = ui.clone();
                for &i in &which {
                    let t = &mut u.textures[i];
                    (t.width, t.height, t.levels, t.format) = c;
                    t.bytes = Arc::new((0..bytes(c)).map(|_| dice.of(256) as u8).collect());
                }
                u
            };
            let o = |u: &Ui| outside(u, 0x80_4000_0000);
            let first = with(chains[0]);
            let Ok(mut k) = build_beside(&base, &pipes, &first, None, &o(&first)).and_then(|j| Kept::new(j, &pipes, &first, &o(&first))) else { continue };
            for (what, c) in [("other bytes", chains[0]), ("another room", chains[1]), ("another order", chains[2]), ("other lengths", chains[3]), ("another format", chains[4]), ("and other bytes", chains[4]), ("back", chains[0])] {
                let u = with(c);
                let f = build_beside(&base, &pipes, &u, None, &o(&u)).unwrap_or_else(|e| panic!("{name}, {what}: {e}"));
                if let Err(e) = k.patch(&pipes, &u, &o(&u), true) { panic!("{name}, {what}: {e}") }
                let j = &k.job;
                if j.snap.bufs != f.snap.bufs || j.snap.parts != f.snap.parts || (&j.ours, &j.buffers, &j.textures) != (&f.ours, &f.buffers, &f.textures) || j.pass != f.pass || j.built != f.built {
                    *wrong.entry(what).or_default() += 1;
                    k = Kept::new(f, &pipes, &u, &o(&u)).unwrap();
                    continue;
                }
                let to = o(&u).target(&u);
                let (desc, x) = kicker.on(to, target_format(u.format).unwrap()).finish_as(to, &j.snap, u.load).map_err(|e| format!("{e:?}")).unwrap();
                check_beside(&base, &x, j, &u, &pipes, &desc, &crate::pvrexec::reserved(&desc), &o(&u)).unwrap_or_else(|e| panic!("{name}, {what}: {e}"));
                n += 1;
            }
        }
        println!("KEPT {n} patched jobs with chains are the ones built anew; not: {wrong:?}");
        assert!(wrong.is_empty() && n > 200, "{n}, {wrong:?}");
    }

    /// `SMELT_BENCH=seconds`: a patch, with and without the bytes of the pass's buffers, against making and checking the same pass anew. A release build says something.
    #[test]
    fn patches_over_and_over() {
        let Some(secs) = std::env::var("SMELT_BENCH").ok().and_then(|v| v.parse::<u64>().ok()) else { return };
        let Some((dir, base, pipes, passes)) = roomy() else { return println!("SKIP: no pm4 or grabs") };
        let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, crate::uipass::tests::region());
        let mut maker = TestMaker::new(&base);
        let mut dice = Dice(7);
        let mut all: Vec<_> = passes.iter().filter(|p| p.1.draws.len() >= 8).filter_map(|(_, ui)| {
            let (o, l) = (outside(ui, 0x80_4000_0000), like(ui, 124, &mut dice));
            let lo = outside(&l, 0x80_4100_0000);
            let mut k = Kept::new(build_beside(&base, &pipes, ui, None, &o).ok()?, &pipes, ui, &o).ok()?;
            k.patch(&pipes, &l, &lo, true).ok()?;
            Some((k, ui.clone(), o, l, lo))
        }).collect();
        let (until, mut laps): (_, BTreeMap<&str, Vec<u64>>) = (Instant::now() + Duration::from_secs(secs), BTreeMap::new());
        let mut time = |n: &'static str, f: &mut dyn FnMut()| { let t = Instant::now(); f(); laps.entry(n).or_default().push(t.elapsed().as_nanos() as u64) };
        let mut words = Vec::new();
        while Instant::now() < until {
            for (k, ui, o, l, lo) in &mut all {
                for (u, o) in [(&*ui, &*o), (&*l, &*lo)] {
                    time("patch", &mut || k.patch(&pipes, u, o, false).unwrap());
                    words.push(k.wrote());
                }
                time("pipes cloned", &mut || drop(std::hint::black_box(ui.pipes.clone())));
                time("their samplers", &mut || drop(std::hint::black_box(ui.pipes.iter().map(|p| (*p.samplers).clone()).collect::<Vec<_>>())));
                time("patch and bytes", &mut || k.patch(&pipes, ui, o, true).unwrap());
                time("anew", &mut || { let m = maker.make(&base, &kicker, &pipes, ui, None, o).unwrap(); maker.done(m.job.snap) });
            }
        }
        words.sort();
        println!("BENCH {} passes of {:?} draws, words written: {} at the median, {} at most", all.len(), all.iter().map(|a| a.1.draws.len()).collect::<Vec<_>>(), words[words.len() / 2], words[words.len() - 1]);
        let pipes_of = |f: &dyn Fn(&Pipe) -> usize| { let mut v: Vec<usize> = all.iter().map(|a| a.1.pipes.iter().map(f).sum()).collect(); v.sort(); v[v.len() / 2] };
        println!("BENCH pipelines a pass {} at the median, their sampler arrays {} bytes", pipes_of(&|_| 1), pipes_of(&|p| p.samplers.iter().map(|b| 4 * b.words.len()).sum()));
        for (n, mut v) in laps { v.sort(); println!("BENCH {n:16} median {:7.1} us, 90 % {:7.1}, {} times", v[v.len() / 2] as f64 / 1000.0, v[v.len() * 9 / 10] as f64 / 1000.0, v.len()) }
    }
}
