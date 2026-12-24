//! Recorded UI jobs once more, alone, without iOS and without Vulkan (`examples/ui_replay.rs`): which job a recording is, the comparison with the
//! picture Vulkan made of it, and a chain of two, a composite and then the display's pass that samples what the composite drew.
//!
//! **The chain.** Both jobs are sent as recorded, words and all. What changes is the second one's memory: the copy of the picture that the recording
//! holds where its one image entry points is taken out of the job, and the first job's target is mapped there instead. The two have the same form,
//! 780x1740 BGRA8 in rows of 3120 bytes, and [`source`] refuses an entry that says anything else.
//!
//! **RGBA8's channel order: red is the first byte.** shadow110 drew the display's pass of iOS's home screen (86,074 colours) with this target state,
//! and the bytes were those of Vulkan's own image of that format, red and blue apart; so were late2's passes 3030 and 3054, live and in 58,000 colours.
//! The display's other recordings are the grey boot logo. [`shown`] says of a picture whether it can tell the two orders apart.
//!
//! **The display's filter.** Its shader samples with a linear filter at the texels' middle, but the coordinate comes out a hair before it, so the texel to
//! the left and the one above get 1/256 each, or nothing. So the display's picture is not a copy, and a channel can be two off its texel where both
//! neighbours are far from it. Read off four pictures, three of them Vulkan's own (late2's `equal-3` and `equal-4`, own4's `equal-1`) and m0a's:
//!
//! | | one off | two off | furthest from the filter's unrounded value |
//! |---|---|---|---|
//! | late2 `equal-3`, Vulkan | 6,324 | 9 | 0.581 |
//! | late2 `equal-4`, Vulkan | 6,583 | 9 | 0.581 |
//! | own4 `equal-1`, Vulkan | 500 | 0 | 0.556 |
//! | m0a, ours alone | 9,739 | 13 | 0.593 |
//!
//! [`shown`] judges by the last column, not by a count of steps.

use std::sync::Arc;

use smelt_cmd::desc::Desc;
use smelt_cmd::snap::{Buf, Snapshot};

use crate::hybrid::{Kicked, Step};
use crate::iosgpu::{Kicker, ReplayKicker};
use crate::pvrexec::HostRegion;
use crate::uilive::{Difference, content, difference, grey};
use crate::uimips;
use crate::uipass::{self, BGRA8, IMAGE_FIRST, IMAGES, RGBA8, Span, TARGET, Texture};

/// Bytes a row and bytes of a whole picture.
pub const ROW: usize = 4 * TARGET.0 as usize;
pub const BYTES: usize = ROW * TARGET.1 as usize;
/// Whole pages of it: what is mapped.
pub const PAGES: u64 = (BYTES as u64).next_multiple_of(0x1000);

/// What a recorded job is.
#[derive(Clone, Debug)]
pub struct Known {
    pub desc: Desc,
    /// The pass loads its target.
    pub load: bool,
}

/// Finds the job `s` to be one that `kicker` finishes for a target of `format`: finishing it again gives its Desc and must change no word. The words of
/// the target are different for each format, so the job itself says what it draws into. `say` gets a line for each try that failed.
pub fn known(kicker: &mut ReplayKicker, s: &Snapshot, format: u64, say: &mut dyn FnMut(String)) -> Option<Known> {
    if let Err(Step::Refuse(e) | Step::Fault(e)) = kicker.set_format(format) {
        say(e);
        return None;
    }
    for load in [true, false] {
        match kicker.finish(s, load) {
            Ok((desc, t)) if t.bufs == s.bufs && t.parts == s.parts => return Some(Known { desc, load }),
            Ok((_, t)) => {
                let n = |b: &Buf, c: &Buf| b.words.iter().zip(&c.words).enumerate().filter(|(_, (x, y))| x != y).map(|(i, _)| b.va + 4 * i as u64).collect::<Vec<_>>();
                let d: Vec<u64> = t.bufs.iter().zip(&s.bufs).flat_map(|(b, c)| n(b, c)).collect();
                say(format!("finish(load {load}) changes {} words, first {:x?}; parts the same: {}", d.len(), d.iter().take(6).collect::<Vec<_>>(), t.parts == s.parts));
            }
            Err(Step::Refuse(e) | Step::Fault(e)) => say(format!("finish(load {load}): {e}")),
        }
    }
    None
}

/// The address of the one picture the job samples: its image entry must be, word for word, that of a 780x1740 BGRA8 picture in rows without gaps.
pub fn source(s: &Snapshot) -> Result<u64, String> {
    let first = IMAGES + 0x20 * IMAGE_FIRST as u64;
    let (b, at) = s.bufs.iter().find(|b| b.va <= first && first < b.va + 4 * b.words.len() as u64).map(|b| (b, ((first - b.va) / 4) as usize))
        .ok_or("refused: chain-source: the job has no image entries")?;
    // The rest of the entries' first page, where all of a job's are.
    let end = ((IMAGES + 0x1000 - b.va) / 4).min(b.words.len() as u64) as usize;
    let entries: Vec<&[u32]> = b.words[at..end].chunks(8).collect();
    let used = entries.iter().filter(|e| e.iter().any(|&w| w != 0)).count();
    if used != 1 || entries[0].iter().all(|&w| w == 0) {
        return Err(format!("refused: chain-source: the job samples {used} pictures, not one"));
    }
    let va = entries[0][2] as u64 | (entries[0][3] as u64 & 0xff) << 32;
    let t = Texture { format: BGRA8 as u32, swizzle: [2, 3, 4, 5], width: TARGET.0, height: TARGET.1, word: 0, levels: 1, bytes: Arc::default() };
    let want = uipass::image(&t, va, Some(&Span { va, size: PAGES, row: TARGET.0, placed: false }))?;
    if va % 0x1000 != 0 || entries[0] != want {
        return Err(format!("refused: chain-source: the picture's entry {:08x?} is not that of 780x1740 BGRA8 in rows of 3120 bytes", entries[0]));
    }
    Ok(va)
}

/// The job without its memory from `va` on, `len` bytes, all of which it must have; what lies beside them in the same buffers stays.
pub fn without(s: &Snapshot, va: u64, len: u64) -> Result<Snapshot, String> {
    let end = va + len;
    let (mut bufs, mut held) = (Vec::new(), 0);
    for b in &s.bufs {
        let (from, to) = (b.va, b.va + 4 * b.words.len() as u64);
        if to <= va || end <= from {
            bufs.push(b.clone());
            continue;
        }
        held += to.min(end) - from.max(va);
        for (x, y) in [(from, va), (end, to)] {
            if x < y {
                bufs.push(Buf { va: x, flags: b.flags, words: b.words[((x - from) / 4) as usize..((y - from) / 4) as usize].to_vec() });
            }
        }
    }
    if held != len {
        return Err(format!("refused: chain-source: the job holds {held:#x} of the picture's {len:#x} bytes"));
    }
    Ok(Snapshot { parts: s.parts.clone(), bufs })
}

/// The bytes of the job from `va` on.
pub fn held(s: &Snapshot, va: u64, len: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        let at = va + out.len() as u64;
        let b = s.bufs.iter().find(|b| b.va <= at && at < b.va + 4 * b.words.len() as u64)?;
        out.extend(b.words[((at - b.va) / 4) as usize..].iter().flat_map(|w| w.to_le_bytes()));
    }
    out.truncate(len);
    Some(out)
}

/// Where the pass's own buffers (vertices, indices, constants) lie in a job of `uipass`: from [`uipass::DATA`] to the first picture behind them, whole pages. Refused if the job has none, or not all of it.
pub fn buffers(s: &Snapshot) -> Result<(u64, u64), String> {
    let no = |e: &str| format!("refused: own-buffers: {e}");
    let end = s.bufs.iter().filter(|b| (uipass::DATA..uipass::DATA + uipass::DATA_MOST).contains(&b.va)).map(|b| b.va + 4 * b.words.len() as u64).max().ok_or_else(|| no("the job has no such memory"))?;
    let entries = held(s, IMAGES + 0x20 * IMAGE_FIRST as u64, 0x1000 - 0x20 * IMAGE_FIRST as usize).ok_or_else(|| no("no image entries"))?;
    let word = |e: &[u8], i: usize| u32::from_le_bytes([e[4 * i], e[4 * i + 1], e[4 * i + 2], e[4 * i + 3]]);
    let pictures = entries.chunks_exact(0x20).filter(|e| e.iter().any(|&b| b != 0)).map(|e| word(e, 2) as u64 | (word(e, 3) as u64 & 0xff) << 32);
    let end = pictures.filter(|a| (uipass::DATA..end).contains(a)).min().unwrap_or(end);
    if end == uipass::DATA || end % 0x1000 != 0 { return Err(no(&format!("they end at {end:#x}"))) }
    held(s, uipass::DATA, (end - uipass::DATA) as usize).ok_or_else(|| no("a hole in them"))?;
    Ok((uipass::DATA, end - uipass::DATA))
}

/// The pairs of words in `bytes` that could be an address of the job's own memory, as it is or as it is pushed (less 2^31): (byte, value). A job whose buffers are to be seen half old and half new
/// must have none.
pub fn addresses(bytes: &[u8], s: &Snapshot, d: &Desc) -> Vec<(usize, u64)> {
    let reserved = crate::pvrexec::reserved(d);
    let ours = |a: u64| s.bufs.iter().any(|b| b.va <= a && a < b.va + 4 * b.words.len() as u64) || reserved.iter().any(|r| r.0 <= a && a < r.0 + r.1);
    let pair = |i: usize| u64::from_le_bytes(std::array::from_fn(|k| bytes[i + k]));
    (0..bytes.len().saturating_sub(7)).step_by(4).map(|i| (i, pair(i))).filter(|&(_, v)| ours(v) || ours(v.wrapping_add(1 << 31))).collect()
}

/// A recorded job of `uipass` into the corner of 780x1740 (or into [`uipass::WIDE`]), finished, as the one into a target of its pass's own `size`, as `uishared` makes it for iOS's own image: its Desc, its
/// memory and its TA command. What the size stands in is the term block, the partial render's program, the target's image state and the two commands; each is held to what it must be for the size the job has
/// before it is written. `a_cut_job_is_the_one_made_at_that_size` holds the whole job against one built so.
pub fn cut(base: &crate::iosgpu::IosBase, kicker: &ReplayKicker, s: &Snapshot, k: &Known, size: (u32, u32)) -> Result<(Desc, Snapshot, Vec<u32>), String> {
    use smelt_cmd::{build, multi, passes};
    let no = |e: String| format!("refused: replay-cut: {e}");
    let was = (k.desc.target.width, k.desc.target.height);
    let mut t = s.clone();
    // `old` must lie there; `new` takes its place.
    let swap = |t: &mut Snapshot, at: u64, old: &[u32], new: &[u32], what: &str| -> Result<(), String> {
        let (i, j) = t.find(at, old.len()).ok_or_else(|| no(format!("{what}: {at:#x} is not in the job")))?;
        let w = &mut t.bufs[i].words[j..j + old.len()];
        if w != old || old.len() != new.len() { return Err(no(format!("{what} at {at:#x} is another"))) }
        w.copy_from_slice(new);
        Ok(())
    };
    let rd = |a: u64, n: usize| s.find(a, n).map(|(i, k)| s.bufs[i].words[k..k + n].to_vec());
    let r = multi::read(&rd, uipass::STREAM).map_err(|e| no(format!("the stream does not read back: {e}")))?;
    // The stream has the size in whole tiles.
    if (r.pass.width, r.pass.height) != (was.0.next_multiple_of(32), was.1.next_multiple_of(32)) { return Err(no(format!("the stream says {}x{}", r.pass.width, r.pass.height))) }
    let (full, small) = (multi::build(&r.pass, &r.at).map_err(no)?, multi::build(&multi::Pass { width: size.0, height: size.1, ..r.pass.clone() }, &r.at).map_err(no)?);
    for (a, b) in full.blocks.iter().zip(&small.blocks) {
        if (a.va, a.words.len()) != (b.va, b.words.len()) { return Err(no("another layout".into())) }
        for (i, (x, y)) in a.words.iter().zip(&b.words).enumerate().filter(|(_, (x, y))| x != y) {
            let (Some(x), Some(y)) = (x, y) else { return Err(no("another layout".into())) };
            swap(&mut t, a.va + 4 * i as u64, &[x.0], &[y.0], "the term block")?;
        }
    }
    let program = |(w, h): (u32, u32)| passes::pr_program(&passes::ios_attachments(0), w, h, uipass::spill_va()).map(|p| p.words).map_err(|e| no(e.to_string()));
    swap(&mut t, base.places.pr_usc, &program(was)?, &program(size)?, "the partial render's program")?;
    let kicker = kicker.on(size, k.desc.target.format);
    let state = |d: &Desc| build::target_state(d).words;
    let (old, new) = (state(&k.desc), state(&kicker.desc));
    let places: Vec<u64> = t.bufs.iter().filter(|b| b.va >> 32 == 0xf0).flat_map(|b| b.words.windows(old.len()).enumerate().filter(|(_, w)| **w == old[..]).map(|(i, _)| b.va + 4 * i as u64).collect::<Vec<_>>()).collect();
    if places.is_empty() { return Err(no("the target's image state is not in the job".into())) }
    for at in places { swap(&mut t, at, &old, &new, "the target's image state")? }
    let (desc, mut t) = kicker.finish_as(size, &t, k.load).map_err(|e| no(format!("{e:?}")))?;
    let ta = crate::uishared::round_to_8(&desc, &mut t).map_err(|e| no(e.1))?;
    Ok((desc, t, ta))
}

/// The second job of a chain, ready: nothing has been sent, and every refusal is behind it.
pub struct Second {
    pub desc: Desc,
    pub job: Snapshot,
    /// Where the first job's target goes.
    pub va: u64,
}

/// Makes the display's recorded job sample another picture than its own. `kicker` is its own, with a target of its own.
pub fn second(kicker: &mut ReplayKicker, s: &Snapshot, say: &mut dyn FnMut(String)) -> Result<Second, String> {
    let k = known(kicker, s, RGBA8, say).ok_or("refused: chain-display: not a job into 780x1740 RGBA8 that this kicker finished")?;
    if k.load {
        return Err("refused: chain-display: it loads its target; the display's pass, as it ran, does not".into());
    }
    let va = source(s)?;
    let job = without(s, va, PAGES)?;
    // The picture must hide nothing of the job, the target or what only the GPU uses.
    let hidden = crate::pvrexec::reserved(&k.desc).into_iter().chain([(k.desc.layout.image, k.desc.layout.image_size)]);
    if let Some(h) = hidden.into_iter().find(|h| h.0 < va + PAGES && va < h.0 + h.1) {
        return Err(format!("refused: chain-source: the picture's place {va:#x} lies in {:#x}+{:#x}", h.0, h.1));
    }
    if let Some(why) = crate::pvrexec::lost(&k.desc, &job, &[(va, PAGES)]) {
        return Err(format!("refused: chain-source: {why}"));
    }
    Ok(Second { desc: k.desc, job, va })
}

/// Sends it, once. `picture`: the first job's target ([`crate::PvrExecutor::target_view`]), after its fence.
pub fn show(kicker: &mut ReplayKicker, s: &Second, picture: Arc<HostRegion>) -> Result<Kicked, Step> {
    if crate::uisession::on() {
        return Err(Step::Refuse("chain-session: SMELT_UI_SESSION=1 keeps the pictures elsewhere".into()));
    }
    if picture.len() as u64 != PAGES {
        return Err(Step::Refuse(format!("chain-source: a picture of {:#x} bytes", picture.len())));
    }
    kicker.kick_beside(&s.desc, &s.job, Vec::new(), &[(s.va, picture)], &[], None, None, None, None)
}

/// How many pixels two pictures differ in.
pub fn apart(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0).filter(|(p, q)| p != q).count()
}

/// Whether the GPU left the target as it was: `was` is the earlier picture of a pass that loads, None the fill of one that does not. A job the GPU drops
/// ends with its fence in time (shadow105; all3's submit 147), so the fence does not tell.
fn untouched(was: Option<&[u8]>, ours: &[u8]) -> bool {
    match was { Some(w) => w == ours, None => ours.iter().all(|&b| b == crate::iosgpu::UNWRITTEN) }
}

/// Our picture against Vulkan's, and whether it shows that we drew what Vulkan did. A pass that changes no pixel shows nothing: a dropped job looks the same.
pub fn verdict(theirs: &[u8], was: Option<&[u8]>, ours: &[u8]) -> (String, bool) {
    let (line, equal) = compared(theirs, ours);
    if untouched(was, ours) {
        return match was {
            Some(w) if w == theirs => (format!("SAYS NOTHING: the pass changes no pixel, so a dropped job looks the same. {line}"), false),
            _ => (format!("DROPPED: the target is as it was before the pass. {line}"), false),
        };
    }
    (line, equal)
}

/// A recorded pass into level `level` + 1 of a `width` x `height` BGRA8 texture with `levels` levels, which it samples at `level` alone; `at`: where in the job the shader reads which
/// level it is to sample, a float.
#[derive(Clone, Copy, Debug)]
pub struct Chain { pub width: u32, pub height: u32, pub levels: u32, pub level: u32, pub at: u64 }

/// The job with that one level as a picture of its own, in rows and without levels, in place of the whole chain, as `uichain` gives it to a pass; and with `asks` for the level the shader
/// asks for. Nothing else changes: the image entry, the texels where the chain was, that float. Refused if the job is not as `c` says.
pub fn one_level(s: &Snapshot, c: &Chain, asks: f32) -> Result<Snapshot, String> {
    let no = |e: &str| format!("refused: one-level: {e}");
    let mut s = s.clone();
    let read = |s: &Snapshot, a: u64, n: usize| -> Option<Vec<u32>> {
        (0..n as u64).map(|i| s.bufs.iter().find(|b| b.va <= a + 4 * i && a + 4 * i < b.va + 4 * b.words.len() as u64).map(|b| b.words[((a + 4 * i - b.va) / 4) as usize])).collect()
    };
    let first = IMAGES + 0x20 * IMAGE_FIRST as u64;
    let entries = read(&s, first, 16).ok_or_else(|| no("the job has no image entries"))?;
    if entries[8..].iter().any(|&w| w != 0) { return Err(no("the job samples more than one picture")) }
    let va = entries[2] as u64 | (entries[3] as u64 & 0xff) << 32;
    let whole = Texture { format: BGRA8 as u32, swizzle: [2, 3, 4, 5], width: c.width, height: c.height, word: 0, levels: c.levels, bytes: Arc::default() };
    if c.level >= c.levels || uipass::image(&whole, va, None)? != entries[..8] { return Err(no("its picture is another")) }
    if read(&s, c.at, 1) != Some(vec![(c.level as f32).to_bits()]) { return Err(no("the shader does not ask for that level there")) }
    // A pushed address is the address less 2^31 (`pushbind`).
    let names = |b: &Buf| b.words.windows(2).any(|w| w[0] as u64 | (w[1] as u64) << 32 == c.at - 0x8000_0000);
    if !s.bufs.iter().any(names) { return Err(no("nothing in the job points there")) }
    // Every texel's place, by placing its number.
    let numbers: Vec<u8> = (1..=uimips::rows_bytes(c.width, c.height, c.levels, 4) as u32 / 4).flat_map(u32::to_le_bytes).collect();
    let placed = uimips::place(&numbers, c.width, c.height, c.levels, 4)?;
    let chain = read(&s, va, placed.len() / 4).ok_or_else(|| no("the job does not hold its picture"))?;
    let mut texels = vec![0; numbers.len() / 4];
    for (n, t) in placed.as_chunks::<4>().0.iter().zip(&chain) {
        match u32::from_le_bytes(*n) { 0 => {} n => texels[n as usize - 1] = *t }
    }
    let rows: Vec<u8> = texels.into_iter().flat_map(u32::to_le_bytes).collect();
    let bytes = uimips::level_rows(&rows, c.width, c.height, c.level, 4).ok_or_else(|| no("no such level"))?.to_vec();
    let (width, height) = (uimips::extent(c.width, c.level), uimips::extent(c.height, c.level));
    let entry = uipass::image(&Texture { levels: 1, width, height, bytes: Arc::new(bytes.clone()), ..whole }, va, None)?;
    let mut put = |a: u64, w: &[u32]| for (i, w) in w.iter().enumerate() {
        let a = a + 4 * i as u64;
        if let Some(b) = s.bufs.iter_mut().find(|b| b.va <= a && a < b.va + 4 * b.words.len() as u64) { b.words[((a - b.va) / 4) as usize] = *w }
    };
    put(va, &vec![0; chain.len()]);
    put(va, &bytes.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect::<Vec<_>>());
    put(first, &entry);
    put(c.at, &[asks.to_bits()]);
    Ok(s)
}

/// The recorded job with its draws `keep` alone, and how many it had. The stream, constants, PDS data, and what names them (the TA record, the background's
/// two sources) are made again by the rules that made the recording; that all of its draws give the recording, word for word, is checked each time.
pub fn only(s: &Snapshot, keep: std::ops::Range<usize>) -> Result<(Snapshot, usize), String> {
    use crate::manydraws::{state_record, writes};
    use smelt_cmd::multi;
    let no = |e: String| format!("refused: replay-draws: {e}");
    let rd = |s: &Snapshot, a: u64, n: usize| s.find(a, n).map(|(i, k)| s.bufs[i].words[k..k + n].to_vec());
    let read = |s: &Snapshot| multi::read(&|a, n| rd(s, a, n), uipass::STREAM).map_err(|e| no(format!("the stream does not read back: {e}")));
    let r = read(s)?;
    let n = r.pass.draws.len();
    if keep.is_empty() || keep.end > n {
        return Err(no(format!("draws {keep:?} of {n}")));
    }
    let part = |p: &str, off: usize| s.parts.get(p).and_then(|v| v.get(off / 4)).copied().ok_or_else(|| no(format!("no {p} +{off:#x}")));
    let record = part("TA", 0x18)? as u64 | (part("TA", 0x1c)? as u64 & 0xff) << 32;
    let sources = [uipass::PDS + part("3D", 0x1d0)? as u64, uipass::PDS + part("3D", 0x1e8)? as u64];
    // The words that name a built pass's memory, by address, and where its own five words lie (four clear values and the second word).
    let names = |b: &multi::Built| {
        let own = b.term + 4 * (b.count_word as u64 + 2);
        let [w0, w2] = state_record(b);
        let at = |a: u64| vec![a as u32, (a >> 32) as u32];
        (vec![(record, vec![w0]), (record + 8, vec![w2]), (sources[0], at(own)), (sources[1], at(own + 0x10))], own)
    };
    let put = |s: &mut Snapshot, a: u64, w: &[u32]| -> Result<(), String> {
        let (i, k) = s.find(a, w.len()).ok_or_else(|| no(format!("{a:#x} is not in the job")))?;
        s.bufs[i].words[k..k + w.len()].copy_from_slice(w);
        Ok(())
    };
    let full = multi::build(&r.pass, &r.at).map_err(no)?;
    let own = rd(s, names(&full).1, 5).ok_or_else(|| no("the pass's own words".into()))?;
    let make = |pass: &multi::Pass| -> Result<Snapshot, String> {
        let b = multi::build(pass, &r.at).map_err(no)?;
        let mut t = s.clone();
        for (a, w) in writes(&full) { put(&mut t, a, &vec![0; w.len()])? }
        for (a, w) in writes(&b) { put(&mut t, a, &w)? }
        let (named, at) = names(&b);
        for (a, w) in named { put(&mut t, a, &w)? }
        put(&mut t, at, &own)?;
        Ok(t)
    };
    let again = make(&r.pass)?;
    if again.bufs != s.bufs {
        let k = again.bufs.iter().zip(&s.bufs).find_map(|(a, b)| a.words.iter().zip(&b.words).position(|(x, y)| x != y).map(|i| b.va + 4 * i as u64));
        return Err(no(format!("made again, the whole job is another one, first at {:#x}", k.unwrap_or(0))));
    }
    // The pipelines the kept draws use, in order of first use, as the stream has them.
    let mut pass = multi::Pass { pipes: vec![], draws: vec![], ..r.pass.clone() };
    let mut which: Vec<usize> = vec![];
    for d in &r.pass.draws[keep.clone()] {
        let pipe = which.iter().position(|&p| p == d.pipe).unwrap_or_else(|| { which.push(d.pipe); which.len() - 1 });
        pass.draws.push(multi::Draw { pipe, ..d.clone() });
    }
    pass.pipes = which.iter().map(|&i| r.pass.pipes[i].clone()).collect();
    let t = make(&pass)?;
    if read(&t)?.pass.draws != pass.draws {
        return Err(no("the shorter stream reads back as other draws".into()));
    }
    Ok((t, n))
}

/// A line about two pictures, and whether they are the same.
pub fn compared(theirs: &[u8], ours: &[u8]) -> (String, bool) {
    if theirs.len() != ours.len() {
        return (format!("DIFFERENT, {} bytes against {}", ours.len(), theirs.len()), false);
    }
    let (d, (colours, filled)) = (difference(theirs, ours, TARGET.0), content(theirs, 4));
    let about = format!("{} pixels: {colours} colours, {filled} pixels not zero{}", theirs.len() / 4,
        if colours < 2 { " (says nothing)" } else if grey(theirs) { " (all grey: red and blue may be exchanged)" } else { "" });
    (if d.pixels == 0 { format!("EQUAL, {about}") } else { format!("DIFFERENT, {}; {about}", off(&d, theirs, ours)) }, d.pixels == 0)
}

fn off(d: &Difference, theirs: &[u8], ours: &[u8]) -> String {
    let Some((x, y)) = d.first else { return "none".into() };
    let at = y as usize * ROW + 4 * x as usize;
    format!("{} pixels ({} by one), at most by {}, first ({x}, {y}) expected {:02x?} got {:02x?}, within {:?}", d.pixels, d.by_one, d.most, &theirs[at..at + 4], &ours[at..at + 4], d.rect)
}

/// `picture` with the first and third byte of each pixel exchanged: BGRA8 as RGBA8.
pub fn exchanged(picture: &[u8]) -> Vec<u8> {
    let mut p = picture.to_vec();
    p.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
    p
}

/// How far, in 65536ths of a step, a channel of the display's picture may lie from the filter's unrounded value: half a step for the rounding to eight bits,
/// and an eighth for what the filter itself rounds. The furthest seen is 0.593 (module doc).
const NEAR: i32 = 5 * 65536 / 8;

/// Pixels of `ours` that are not `want`'s texel as the display's filter gives it (module doc), the most a channel is off what it could be (65536ths), and
/// the first such pixel.
fn misfits(want: &[u8], ours: &[u8]) -> (usize, i32, Option<(usize, usize)>) {
    let w = TARGET.0 as usize;
    let (p, o) = (want.as_chunks::<4>().0, ours.as_chunks::<4>().0);
    let (mut n, mut most, mut first) = (0, 0, None);
    for (i, got) in o.iter().enumerate() {
        let (a, left, up) = (p[i], if i % w > 0 { 1 } else { 0 }, if i >= w { w } else { 0 });
        let off = |lx: i32, ly: i32| (0..4).map(|c| {
            let t = |k: usize| p[i - k][c] as i32;
            let v = (256 - ly) * ((256 - lx) * t(0) + lx * t(left)) + ly * ((256 - lx) * t(up) + lx * t(up + left));
            (got[c] as i32 * 65536 - v).abs()
        }).max().unwrap();
        let d = if *got == a { 0 } else { [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().map(|(x, y)| off(x, y)).min().unwrap() };
        most = most.max(d);
        if d > NEAR {
            n += 1;
            first.get_or_insert((i % w, i / w));
        }
    }
    (n, most, first)
}

/// What the display's RGBA8 picture says when `frame` (BGRA8) was the picture it sampled: right if every pixel is what its filter can give, and if the
/// picture could have shown red and blue the wrong way round.
pub fn shown(frame: &[u8], ours: &[u8]) -> (String, bool) {
    if frame.len() != ours.len() {
        return (format!("DIFFERENT, {} bytes against {}", ours.len(), frame.len()), false);
    }
    let want = exchanged(frame);
    let (d, changed) = (misfits(&want, ours), apart(&want, ours));
    let wrong = misfits(frame, ours);
    let (colours, _) = content(frame, 4);
    let tells = d.0 == 0 && wrong.0 > 0;
    let order = if tells {
        format!("red first; blue first would be wrong in {} pixels", wrong.0)
    } else if wrong.0 == 0 && d.0 > 0 {
        "RED AND BLUE EXCHANGED".into()
    } else if d.0 == 0 {
        "NOT SHOWN which of red and blue is first: the picture has no colour that tells".into()
    } else {
        format!("the first at {:?}; {}", d.2, off(&difference(&want, ours, TARGET.0), &want, ours))
    };
    (format!("{}, {} pixels, {colours} colours: {} the filter cannot give, {changed} it changed, the furthest {:.3} of a step from its unrounded value; {order}",
        if d.0 == 0 { "RIGHT" } else { "DIFFERENT" }, want.len() / 4, d.0, d.1 as f64 / 65536.0), tells)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pvrexec::PvrExecutor;
    use smelt_kmd::abi::{Call, DrmVersion, InMap, InWrapExtMem};
    use smelt_kmd::transport::Recorder;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::mem::offset_of;
    use std::path::PathBuf;
    use std::sync::Mutex;

    /// Host pages mapped for the GPU, in order: host address, GPU address, bytes. And the submits.
    #[derive(Default)]
    struct Log { wraps: Vec<(u64, u64, u64)>, kicks: u32 }
    struct Kernel(Recorder, Arc<Mutex<Log>>, RefCell<HashMap<u64, u64>>);

    impl smelt_kmd::Transport for Kernel {
        fn drm_version(&self, v: &mut DrmVersion) -> Result<(), i32> { self.0.drm_version(v) }
        fn bridge(&self, call: &Call, input: &[u8], output: &mut [u8]) -> Result<(), i32> {
            let at = |o: usize| u64::from_le_bytes(input[o..o + 8].try_into().unwrap());
            self.0.bridge(call, input, output)?;
            match (call.group, call.func) {
                (22, 0) => { self.2.borrow_mut().insert(u64::from_le_bytes(output[..8].try_into().unwrap()), at(offset_of!(InWrapExtMem, cpu_va))); }
                (6, 16) => if let Some(&host) = self.2.borrow().get(&at(offset_of!(InMap, pmr))) {
                    self.1.lock().unwrap().wraps.push((host, at(offset_of!(InMap, addr)), at(offset_of!(InMap, len))));
                },
                (130, 10) => self.1.lock().unwrap().kicks += 1,
                _ => {}
            }
            Ok(())
        }
        fn map(&self, pmr: u64, size: usize) -> Result<*mut u8, i32> { self.0.map(pmr, size) }
        // SAFETY: the caller's contract.
        unsafe fn unmap(&self, ptr: *mut u8, size: usize) { unsafe { self.0.unmap(ptr, size) } }
        fn open_timeline(&self, name: &[u8; 32]) -> Result<i32, i32> { self.0.open_timeline(name) }
        fn poll(&self, fd: i32, timeout_ms: i32) -> Result<bool, i32> { self.0.poll(fd, timeout_ms) }
        fn close(&self, fd: i32) { self.0.close(fd) }
    }

    fn kicker(hangs: bool) -> Option<(ReplayKicker, Arc<Mutex<Log>>)> {
        use smelt_cmd::desc::{Format, Target, Tiling};
        let (dir, base) = uipass::tests::base()?;
        let log = Arc::new(Mutex::new(Log::default()));
        let l = log.clone();
        let mut exec = PvrExecutor::new(Box::new(move || {
            let r = Recorder::new(false);
            Ok(Box::new(Kernel(if hangs { r.unsignalled() } else { r }, l.clone(), Default::default())))
        }), dir, Default::default(), uipass::tests::region());
        (exec.hang_us, exec.total_us) = (u64::MAX, u64::MAX);
        let mut desc = Desc::new(Target { width: TARGET.0, height: TARGET.1, tiling: Tiling::Linear, format: Format::Bgra8 });
        desc.layout.image = ReplayKicker::target_va_for(&base);
        Some((ReplayKicker::new(Arc::new(exec), desc, Default::default(), &base).unwrap(), log))
    }

    /// A recorded job of `out/`, and its picture `name`.
    fn job(run: &str, name: &str) -> Option<(Snapshot, Vec<u8>)> {
        let d = PathBuf::from(std::env::var("PVRSP").ok()?).join("hybrid/shadow1/out").join(run);
        Some((Snapshot::load_tri(&d).ok()?, std::fs::read(d.join(name)).ok()?))
    }
    /// Vulkan changed 295,216, 11,816 and 12,889 pixels of them; of the last one 0.
    const COMPOSITES: [&str; 4] = ["turn4/smelt-ui/equal-3", "ui7/smelt-ui/equal-3", "own4/smelt-ui/equal-2", "ui9/smelt-ui/equal-3"];
    const DROPPED: &str = "all3/smelt-ui/bad-1";
    const DISPLAY: &str = "own4/smelt-ui/equal-1";

    /// A pass of iOS's blur chain, recorded, gets the level it reads alone. Its texels are the chain's, texel by texel, by the shape `uimips` measured; the entry is that of a picture without
    /// levels; of all other words only the level asked for changes, and it is still a job this kicker finished.
    #[test]
    fn a_recorded_pass_of_the_chain_gets_one_level() {
        let Some((mut k, _)) = kicker(false) else { return println!("SKIP: no pm4") };
        for (run, c) in [("turn6/smelt-ui/equal-4", Chain { width: 68, height: 72, levels: 4, level: 2, at: 0x80_1100_0000 + 52032 }),
            ("mips2/smelt-ui/equal-2", Chain { width: 224, height: 112, levels: 4, level: 0, at: 0x80_1100_0000 + 5824 })] {
            let Some((s, _)) = job(run, "vulkan.bgra") else { return println!("SKIP: no {run}") };
            let one = one_level(&s, &c, 5.0).unwrap();
            assert!(known(&mut k, &one, BGRA8, &mut |_| {}).is_some_and(|k| !k.load), "{run}");
            let word = |s: &Snapshot, a: u64| s.bufs.iter().find(|b| b.va <= a && a < b.va + 4 * b.words.len() as u64).map(|b| b.words[((a - b.va) / 4) as usize]).unwrap();
            let (entry, va) = (IMAGES + 0x20 * IMAGE_FIRST as u64, 0x80_1104_1000);
            assert_eq!(word(&s, entry + 8) as u64 | 0x80 << 32, va);
            // Morton order inside the level's block, whose sides are its own rounded up (the longer side's rest above).
            let (w, h) = (c.width >> c.level, c.height >> c.level);
            let at = va + uimips::offsets(c.width, c.height, c.levels, 4)[c.level as usize];
            let m = w.next_power_of_two().min(h.next_power_of_two()).ilog2();
            let mut seen = std::collections::BTreeSet::new();
            for y in 0..h {
                for x in 0..w {
                    let i = (0..m).fold(0, |i, k| i | (x >> k & 1) << (2 * k) | (y >> k & 1) << (2 * k + 1)) | (x >> m | y >> m) << (2 * m);
                    assert_eq!(word(&one, va + 4 * (y * w + x) as u64), word(&s, at + 4 * i as u64), "{run} {x} {y}");
                    seen.insert(word(&one, va + 4 * (y * w + x) as u64));
                }
            }
            assert!(seen.len() > 50, "{run}: {} colours", seen.len());
            let changed: Vec<u64> = s.bufs.iter().zip(&one.bufs).flat_map(|(a, b)| a.words.iter().zip(&b.words).enumerate().filter(|(_, (x, y))| x != y).map(|(i, _)| a.va + 4 * i as u64)).collect();
            let size = uimips::offsets(c.width, c.height, c.levels, 4)[c.levels as usize];
            assert!(changed.iter().all(|&a| a == c.at || a >= entry && a < entry + 0x20 || a >= va && a < va + size), "{run}");
            assert!(changed.contains(&c.at) && s.parts == one.parts);
            for bad in [Chain { level: c.level + 1, ..c }, Chain { width: c.width - 1, ..c }, Chain { at: c.at + 4, ..c }] { assert!(one_level(&s, &bad, 0.0).is_err_and(|e| e.contains("one-level"))) }
        }
    }

    /// The two recorded composites are BGRA8 passes that load, the display's an RGBA8 one that does not, and neither is the other.
    #[test]
    fn a_job_says_what_it_draws_into() {
        let Some((mut k, _)) = kicker(false) else { return println!("SKIP: no pm4") };
        for c in COMPOSITES {
            let Some((s, _)) = job(c, "vulkan.bgra") else { return println!("SKIP: no {c}") };
            assert!(known(&mut k, &s, BGRA8, &mut |_| {}).unwrap().load, "{c}");
            assert!(known(&mut k, &s, RGBA8, &mut |_| {}).is_none(), "{c}");
        }
        let (s, _) = job(DISPLAY, "vulkan.bgra").unwrap();
        assert!(!known(&mut k, &s, RGBA8, &mut |_| {}).unwrap().load);
        assert!(known(&mut k, &s, BGRA8, &mut |_| {}).is_none());
    }

    /// The recorded display job has the 3D command, the target's state and the programs of shadow110's, whose coloured picture was Vulkan's.
    #[test]
    fn the_displays_target_is_shadow110s() {
        let ran = PathBuf::from(std::env::var("PVRSP").unwrap_or_default()).join("hybrid/shadow1/kick/shadow110/smelt-kick/0");
        let (Ok(ran), Some((s, _))) = (Snapshot::load_tri(&ran), job(DISPLAY, "vulkan.bgra")) else { return println!("SKIP: no recordings") };
        assert_eq!(s.parts["3D"], ran.parts["3D"]);
        for (a, n) in [(smelt_cmd::fixed::U_EOR, 10), (0xf0_4003_1000, 10), (smelt_cmd::fixed::U_BG, 12)] {
            assert_eq!(uipass::tests::rd(&s, a, n).unwrap(), uipass::tests::rd(&ran, a, n).unwrap(), "{a:#x}");
        }
    }

    /// The module doc's table, from the recordings: Vulkan's pictures and the ones they sampled, and m0a's.
    #[test]
    fn the_displays_filter_gives_the_left_and_upper_texel_a_256th() {
        let mut seen = vec![];
        for (run, ones, twos, colour) in [("late2/smelt-ui/equal-3", 6324, 9, true), ("late2/smelt-ui/equal-4", 6583, 9, true), (DISPLAY, 500, 0, false)] {
            let Some((s, theirs)) = job(run, "vulkan.bgra") else { println!("SKIP: no {run}"); continue };
            seen.push((run, held(&s, source(&s).unwrap(), BYTES).unwrap(), theirs, ones, twos, colour));
        }
        let m0a = PathBuf::from(std::env::var("PVRSP").unwrap_or_default()).join("hybrid/shadow1/out/m0a");
        if let (Ok(frame), Ok(ours)) = (std::fs::read(m0a.join("picture.bgra")), std::fs::read(m0a.join("display.rgba"))) { seen.push(("m0a", frame, ours, 9739, 13, true)) }
        for (run, frame, got, ones, twos, colour) in &seen {
            let d = difference(&exchanged(frame), got, TARGET.0);
            assert_eq!((d.by_one, d.pixels - d.by_one, d.most), (*ones, *twos, 1 + (*twos > 0) as u32), "{run}");
            let (line, right) = shown(frame, got);
            println!("REPLAY {run}: {line}");
            assert!(line.starts_with("RIGHT, ") && right == *colour && line.contains(if *colour { "red first" } else { "NOT SHOWN" }), "{run}: {line}");
            // The same picture a pixel to the right, or with one channel three off, is not what the filter gives.
            assert!(!shown(frame, &[&got[got.len() - 4..], &got[..got.len() - 4]].concat()).0.starts_with("RIGHT"));
            let mut o = got.clone();
            let i = o.iter().position(|&b| (3..250).contains(&b)).unwrap();
            o[i] += 3;
            assert!(shown(frame, &o).0.starts_with("DIFFERENT"), "{run}");
        }
    }

    /// The chain on a kernel that draws nothing: the second job goes out once, with the first one's own pages where its picture was, and with every other
    /// byte as recorded.
    #[test]
    fn the_second_job_samples_the_firsts_target() {
        let (Some((mut one, la)), Some((mut two, lb))) = (kicker(false), kicker(false)) else { return println!("SKIP: no pm4") };
        let (Some((a, theirs)), Some((b, _))) = (job(COMPOSITES[0], "vulkan.bgra"), job(DISPLAY, "vulkan.bgra")) else { return println!("SKIP: no recordings") };
        let k = known(&mut one, &a, BGRA8, &mut |_| {}).unwrap();
        let s = second(&mut two, &b, &mut |_| {}).unwrap();
        // The page of zeros behind the picture stays, and nothing else of the job moved.
        assert_eq!(held(&s.job, s.va + PAGES, 0x1000), Some(vec![0; 0x1000]));
        assert!(held(&s.job, s.va, 4).is_none() && held(&s.job, s.va + PAGES - 4, 4).is_none());
        let bytes = |x: &Snapshot| x.bufs.iter().map(|b| 4 * b.words.len() as u64).sum::<u64>();
        assert_eq!(bytes(&b) - bytes(&s.job), PAGES);
        for x in &s.job.bufs { assert_eq!(held(&b, x.va, 4 * x.words.len()).unwrap(), x.words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>()) }
        one.kick_finished(&k.desc, &a, Some((&theirs, ROW))).map_err(|_| ()).unwrap();
        let shown = show(&mut two, &s, one.exec.target_view(PAGES).unwrap());
        if crate::uisession::on() {
            // The first's picture lies in the session, not where the second would look: refused by name, and nothing sent.
            assert!(matches!(shown, Err(Step::Refuse(e)) if e.starts_with("chain-session")) && lb.lock().unwrap().kicks == 0);
            return;
        }
        shown.map_err(|_| ()).unwrap();
        let (la, lb) = (la.lock().unwrap(), lb.lock().unwrap());
        assert_eq!((la.kicks, lb.kicks), (1, 1));
        let target = la.wraps.iter().find(|w| w.1 == k.desc.layout.image).unwrap();
        assert_eq!(lb.wraps.iter().filter(|w| w.0 == target.0).copied().collect::<Vec<_>>(), [(target.0, s.va, PAGES)]);
        assert!(lb.wraps.iter().any(|w| w.1 == s.desc.layout.image && w.0 != target.0), "{:x?}", lb.wraps);
    }

    /// Refused by name, before anything is sent.
    #[test]
    fn what_is_not_the_displays_pass_is_refused() {
        let Some((mut k, log)) = kicker(false) else { return println!("SKIP: no pm4") };
        let (Some((composite, _)), Some((display, _))) = (job(COMPOSITES[2], "vulkan.bgra"), job(DISPLAY, "vulkan.bgra")) else { return println!("SKIP: no recordings") };
        let mut no = |s: &Snapshot| second(&mut k, s, &mut |_| {}).err().unwrap();
        assert!(no(&composite).contains("chain-display"));
        assert!(source(&composite).unwrap_err().contains("samples 2 pictures"));
        let entry = |s: &mut Snapshot, i: usize, w: u32| {
            let (b, at) = s.find(IMAGES + 0x20 * IMAGE_FIRST as u64, 16).unwrap();
            s.bufs[b].words[at + i] ^= w;
        };
        // Another width, another address, a second picture; and a job without a part of the picture.
        for (i, w, why) in [(0, 1 << 27, "is not that of"), (2, 0x10_0000, "the job holds"), (8, 1, "samples 2")] {
            let mut s = display.clone();
            entry(&mut s, i, w);
            assert!(no(&s).contains(why), "{i}: {}", no(&s));
        }
        let mut s = display.clone();
        s.bufs.retain(|b| b.va != source(&display).unwrap() + 0x10_0000);
        assert!(no(&s).contains("the job holds"));
        assert_eq!(log.lock().unwrap().kicks, 0);
    }

    /// Fence or not: what the recordings show of a pass is told by the earlier picture.
    #[test]
    fn a_dropped_job_is_not_called_equal() {
        let all = |run: &str| Some((job(run, "vulkan.bgra")?.1, job(run, "before.bgra")?.1, job(run, "smelt.bgra")?.1));
        for (c, n) in COMPOSITES.iter().zip([295_216, 11_816, 12_889, 0]) {
            let Some((v, b, s)) = all(c) else { return println!("SKIP: no {c}") };
            assert_eq!(apart(&v, &b), n, "{c}");
            let (line, shown) = verdict(&v, Some(&b), &s);
            assert_eq!((line.starts_with("EQUAL"), line.starts_with("SAYS NOTHING"), shown), (n > 0, n == 0, n > 0), "{c}: {line}");
            assert!(n == 0 || verdict(&v, Some(&b), &b).0.starts_with("DROPPED"));
        }
        let Some((v, b, s)) = all(DROPPED) else { return println!("SKIP: no {DROPPED}") };
        let (line, shown) = verdict(&v, Some(&b), &s);
        assert!(line.starts_with("DROPPED") && line.contains("672130 pixels") && !shown, "{line}");
        assert!(verdict(&v, None, &vec![crate::iosgpu::UNWRITTEN; BYTES]).0.starts_with("DROPPED"));
    }

    /// Fewer draws of a recorded job: all of them give the recording itself; a part reads back as that part, with nothing of the target or of the programs
    /// changed, and it is still a job of this kicker's.
    #[test]
    fn a_job_with_fewer_draws() {
        let Some((mut k, _)) = kicker(false) else { return println!("SKIP: no pm4") };
        for run in COMPOSITES.into_iter().chain([DROPPED]) {
            let Some((s, _)) = job(run, "vulkan.bgra") else { return println!("SKIP: no {run}") };
            let n = only(&s, 0..1).unwrap().1;
            let whole = only(&s, 0..n).unwrap().0;
            assert!(whole.bufs == s.bufs && whole.parts == s.parts, "{run}");
            println!("REPLAY {run}: {n} draws");
            for keep in [0..n.div_ceil(2), n / 2..n, 0..1, n - 1..n, n / 3..n / 3 + 2] {
                let t = only(&s, keep.clone()).unwrap().0;
                assert!(known(&mut k, &t, BGRA8, &mut |_| {}).unwrap().load, "{run} {keep:?}");
                assert_eq!(t.parts, s.parts);
                for (a, b) in t.bufs.iter().zip(&s.bufs).filter(|(a, b)| a != b) {
                    assert!([0xeb, 0x80, 0xda].contains(&(a.va >> 32)) && (a.va, a.flags, a.words.len()) == (b.va, b.flags, b.words.len()), "{run} {keep:?} {:#x}", a.va);
                    assert!(a.va < uipass::DATA_VA || a.va >> 32 != 0x80, "{run} {keep:?}: the pass's own data at {:#x}", a.va);
                }
            }
            assert!(only(&s, 0..n + 1).unwrap_err().contains("replay-draws") && only(&s, 2..2).unwrap_err().contains("replay-draws"));
        }
    }

    /// The verdicts: a coloured picture shows which channel is first, and an exchanged one is never called right.
    #[test]
    fn a_picture_shows_the_channels_order() {
        let frame: Vec<u8> = (0..BYTES / 4).flat_map(|i| [(i % 200) as u8, 7, 250, 255]).collect();
        let mut ours = exchanged(&frame);
        assert!(shown(&frame, &ours).1);
        ours[0] -= 1;
        assert!(!shown(&frame, &ours).1 && shown(&frame, &ours).0.starts_with("DIFFERENT"));
        assert!(!shown(&frame, &frame).1 && shown(&frame, &frame).0.contains("EXCHANGED"));
        assert!(!compared(&frame, &ours).1 && compared(&frame, &frame).1);
        assert!(!compared(&frame, &frame[4..]).1);
    }

    /// No fence: the answer is a hang, and the first job's picture is not lent to a second.
    #[test]
    fn after_a_hang_nothing_more_goes_out() {
        let Some((mut k, _)) = kicker(true) else { return println!("SKIP: no pm4") };
        let Some((a, before)) = job(COMPOSITES[0], "before.bgra") else { return println!("SKIP: no recordings") };
        let d = known(&mut k, &a, BGRA8, &mut |_| {}).unwrap().desc;
        let r = k.kick_finished(&d, &a, Some((&before, ROW))).map_err(|_| ()).unwrap();
        assert_ne!(r.fence.wait(std::time::Duration::ZERO), crate::sync::FenceWait::Signalled);
        assert!(k.exec.target_view(PAGES).is_err());
    }

    /// A recorded job cut to its pass's size is, in every word of memory, commands and Desc, the one that `uipass` and `uishared` build for a target of that size.
    #[test]
    fn a_cut_job_is_the_one_made_at_that_size() {
        let Some((dir, base, pipes, passes)) = crate::uipass::tests::recorded() else { return println!("SKIP: no pm4 or grabs") };
        let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, crate::uipass::tests::region());
        let (mut n, mut sizes, mut why) = (0, std::collections::BTreeSet::new(), std::collections::BTreeMap::<String, usize>::new());
        for (name, ui) in passes.iter().filter(|p| p.1.format == BGRA8 && (p.1.width, p.1.height) != TARGET && p.1.width <= TARGET.0 && p.1.height <= TARGET.1) {
            let make = |own: bool| {
                let job = uipass::build_beside(&base, &pipes, ui, None, &uipass::Outside { own_size: own, ..Default::default() })?;
                let size = if own { (ui.width, ui.height) } else { TARGET };
                kicker.on(size, smelt_cmd::desc::Format::Bgra8).finish_as(size, &job.snap, ui.load).map_err(|e| format!("{e:?}"))
            };
            let (Ok((d, s)), Ok((e, mut own))) = (make(false), make(true)) else { *why.entry("not built at both sizes".into()).or_default() += 1; continue };
            let ta = crate::uishared::round_to_8(&e, &mut own).map_err(|e| e.1).unwrap();
            match cut(&base, &kicker, &s, &Known { desc: d, load: ui.load }, (ui.width, ui.height)) {
                Err(e) => *why.entry(e).or_default() += 1,
                Ok((f, c, cta)) => {
                    for (a, b) in c.bufs.iter().zip(&own.bufs) {
                        if let Some(i) = a.words.iter().zip(&b.words).position(|(x, y)| x != y) { panic!("{name}: {}x{}: {:#x} is {:08x}, made at that size {:08x}", ui.width, ui.height, a.va + 4 * i as u64, a.words[i], b.words[i]) }
                    }
                    assert!(c.bufs == own.bufs && c.parts == own.parts && cta == ta && format!("{:?}", (&f.target, f.layout.image, f.layout.image_size, f.layout.ta_buf_size)) == format!("{:?}", (&e.target, e.layout.image, e.layout.image_size, e.layout.ta_buf_size)), "{name}: commands or Desc");
                    n += 1;
                    sizes.insert((ui.width, ui.height));
                }
            }
        }
        println!("CUT {n} jobs of {} sizes are the ones made at that size: {sizes:?}; others: {why:?}", sizes.len());
        assert!(n > 0);
    }
}
