//! Two questions to the GPU that a whole row of iOS's passes rests on (SHARED-TARGETS.md, 18), asked with recorded jobs while iOS is shut down (`examples/ui_two.rs`).
//!
//! **Split:** may a pass load its picture from one buffer and store it in another? As every capture and every job of ours so far has it, both are one. Two places name the target, each with its own state:
//! the background's first word 04001100 the one at 0xf040011000, which is what a pass that loads reads; the end-of-tile program's own data (3D +0x1e8, the background's second word 04001104) the one at
//! + 0x40, and the program itself holds the address it stores to. So the first state alone names the other buffer ([`load_from`]). A job that the GPU drops is seen then without looking in between: its buffer
//! still holds what we filled it with.
//!
//! **Wait:** does a job wait for TWO others? Their fences are merged by the kernel into one. Every kick of the vendor's does that; no job of ours has, on the phone.

use smelt_cmd::desc::Desc;
use smelt_cmd::snap::Snapshot;
use std::sync::Arc;

use crate::iosgpu::UNWRITTEN;
use crate::pvrexec::{ExecError, PvrExecutor};
use crate::uifence::{Link, Ran, Shown, Wait};
use crate::uipass::{LOAD_STATE, PDS};
use crate::uireplay::{BYTES, PAGES, ROW};
use crate::uisession::{Beside, Ends, Host, Job, Settings, Source};

/// Where the buffer that is loaded lies in a split job's address space: among the places of iOS's buffers and textures, behind all that the recorded jobs have there. The session refuses a job that has something under it.
pub const FROM: u64 = 0x80_2000_0000;

/// The finished job of a pass that loads its target, loading what is at `from` instead: eight words, the state at [`LOAD_STATE`]. Refused if anything of what names the target is not as every job of ours has it.
pub fn load_from(desc: &Desc, job: &Snapshot, from: u64) -> Result<Snapshot, String> {
    let no = |what: &str| format!("refused: two-load: {what}");
    let rd = |a: u64, n: usize| job.find(a, n).map(|(i, k)| job.bufs[i].words[k..k + n].to_vec());
    let state = |image: u64| { let mut d = desc.clone(); d.layout.image = image; smelt_cmd::build::target_state(&d).words[..8].to_vec() };
    let own = state(desc.layout.image);
    if rd(LOAD_STATE, 8).as_ref() != Some(&own) || rd(LOAD_STATE + 0x40, 8).as_ref() != Some(&own) { return Err(no("the two states are not the target's")) }
    let word = |off: usize| -> Option<u32> {
        let d = rd(PDS + *job.parts.get("3D")?.get(off / 4)? as u64, 2)?;
        rd(d[0] as u64 | (d[1] as u64) << 32, 1).map(|w| w[0])
    };
    if (word(0x1d0), word(0x1e8)) != (Some(0x0400_1100), Some(0x0400_1104)) { return Err(no("the background and the end of a tile do not name one state each")) }
    if rd(smelt_cmd::fixed::U_EOR, 2).as_deref() != Some(&smelt_cmd::size::usc_addr_words(desc.layout.image)[..]) { return Err(no("the end-of-tile program does not name the target")) }
    if from % 0x1000 != 0 || from == desc.layout.image { return Err(no("no place for a second buffer")) }
    let mut s = job.clone();
    let (i, k) = s.find(LOAD_STATE, 8).ok_or_else(|| no("no state"))?;
    s.bufs[i].words[k..k + 8].copy_from_slice(&state(from));
    Ok(s)
}

/// The Desc of a recorded job whose table of scissors is to end where the RECORDING ends it, too early: the GPU dropped it, every time. `desc` is the one of the job with the right table.
pub fn as_recorded(desc: &Desc, recorded: &Snapshot) -> Result<Desc, String> {
    let d3 = recorded.parts.get("3D").filter(|w| w.len() > 0xac / 4).ok_or("refused: two-table: no 3D command")?;
    let at = |o: usize| d3[o / 4] as u64 | (d3[o / 4 + 1] as u64) << 32;
    let mut d = desc.clone();
    if at(0x98) != d.layout.geom_a || at(0xa0) != at(0xa8) || !(d.layout.geom_a + 0x80..d.layout.geom_b).contains(&at(0xa0)) {
        return Err(format!("refused: two-table: it ends at {:#x}, the right one at {:#x}: this job would not be dropped", at(0xa0), d.layout.geom_b));
    }
    d.layout.geom_b = at(0xa0);
    Ok(d)
}

/// 780x1740 pixels of noise, none of them our filling: alpha is 255.
pub fn noise() -> Vec<u8> {
    let mut x = 0x9e37_79b9u32;
    (0..BYTES / 4).flat_map(|_| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        (x | 0xff00_0000).to_le_bytes()
    }).collect()
}

/// What one of the three submits left.
pub struct Left {
    pub picture: Vec<u8>,
    /// The buffer it loaded from, afterwards. None: it loaded its own target.
    pub from: Option<Vec<u8>>,
    pub ends: Option<Ends>,
}

/// A finished job and its Desc.
pub type Finished<'a> = (&'a Desc, &'a Snapshot);

/// The three submits, one after the other, each looked at before the next: `whole` as today, `split` ([`load_from`] of it) and `dropped`. `see` gets each one's number and what it left; false: no more goes.
pub fn split(exec: &PvrExecutor, whole: Finished, split: Finished, dropped: Finished, before: &[u8], see: &mut dyn FnMut(usize, Left) -> bool) -> Result<(), ExecError> {
    exec.ui_with(Settings { slots: 1, tails: true, look: true, append: false, timelines: false, fences: false });
    // The session refuses a table that ends too early, whoever made the job. This one is to be dropped.
    exec.ui_let_one_be_dropped(dropped.0.layout.geom_b)?;
    let from = Arc::new(crate::uisession::pages(PAGES as usize)?);
    for (n, (desc, snap)) in [whole, split, dropped].into_iter().enumerate() {
        let pitch = desc.target.row_pitch() as usize;
        if pitch != ROW || before.len() != BYTES { return Err(ExecError::Region(format!("rows of {pitch} bytes, {} before", before.len()))) }
        // SAFETY: `PAGES` bytes of our own, and no job is on its way.
        unsafe { std::ptr::copy_nonoverlapping(before.as_ptr(), from.ptr(), BYTES) };
        let own = n == 0;
        let host = (!own).then_some(Host { va: FROM, memory: &from, clean: true });
        let t = exec.ui_lay(&Job { desc, snap, fill: Some(UNWRITTEN), before: own.then_some((before, ROW, pitch)), after: &[], anew: false, changes: None, source: None, onto: None, unordered: false,
            beside: Beside { host, ..Beside::default() } })?;
        exec.ui_kick(t, None)?;
        exec.ui_wait(t)?;
        // SAFETY: as above, the job is done.
        let held = (!own).then(|| unsafe { std::slice::from_raw_parts(from.ptr(), BYTES) }.to_vec());
        let left = Left { picture: exec.ui_picture(t, BYTES)?, from: held, ends: exec.ui_ends(t) };
        exec.ui_release(t);
        if !see(n, left) { return Ok(()) }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Judged { Right, Wrong, Nothing }

/// What submit `n` (from 0) of [`split`] says, beside `today`, the picture of the first.
pub fn judge(n: usize, before: &[u8], today: &[u8], left: &Left) -> (String, Judged) {
    let px = |b: &[u8]| b.as_chunks::<4>().0.to_vec();
    let (now, was, today) = (px(&left.picture), px(before), px(today));
    let filled = now.iter().filter(|p| **p == [UNWRITTEN; 4]).count();
    let all = now.len();
    if left.from.as_ref().is_some_and(|f| f != before) { return ("the buffer it loaded from is another now".into(), Judged::Wrong) }
    if n == 0 {
        let changed = now.iter().zip(&was).filter(|(a, b)| a != b).count();
        // Both must be there: what the pass drew, and what it left, which alone shows from where it loaded.
        return (format!("it changed {changed} of {all} pixels"), if changed == 0 || changed == all { Judged::Nothing } else { Judged::Right });
    }
    if n == 2 { return (format!("{filled} of {all} pixels are our filling"), if filled == all { Judged::Right } else { Judged::Wrong }) }
    let other = now.iter().zip(&today).filter(|(a, b)| a != b).count();
    let kept: Vec<usize> = (0..all.min(today.len()).min(was.len())).filter(|&i| today[i] == was[i]).collect();
    let why = if other == 0 { "" } else if filled == all { ": all our filling, nothing was drawn or stored there" }
        else if kept.iter().all(|&i| now[i] == [UNWRITTEN; 4]) { ": where the pass draws nothing our filling came through, so it loaded the buffer it stores to" } else { "" };
    (format!("{other} of {all} pixels are not those of submit 1{why}"), if other == 0 { Judged::Right } else { Judged::Wrong })
}

/// Three jobs: `composite` twice, on their way beside each other, and `shown`, which samples the target of the first. Three times: with the CPU waiting for each; `shown` behind the first alone, which must be
/// enough for its picture and lets it overtake the second; and behind both. Nine submits. The first round makes the slots too, so that the others overlap ([`crate::uifence::run`]).
pub fn wait(exec: &PvrExecutor, composite: &Link, shown: &Link) -> Result<[Ran; 3], ExecError> {
    let va = shown.source.ok_or_else(|| ExecError::Region("the third job samples nothing".into()))?;
    exec.ui_with(crate::uifence::settings(Wait::Gpu));
    let lay = |l: &Link, source: Option<Source>, after: &[u64]| exec.ui_lay(&Job { desc: l.desc, snap: l.job, fill: Some(UNWRITTEN), before: l.before.map(|b| (b, ROW, l.desc.target.row_pitch() as usize)), after, anew: false,
        changes: None, source, onto: None, unordered: false, beside: Beside::default() });
    let mut rounds = Vec::new();
    for behind in [None, Some(1), Some(2)] {
        let mut t = Vec::new();
        for k in 0..3 {
            let first = t.first().copied();
            let source = first.filter(|_| k == 2).map(|job| Source { va, len: PAGES, job });
            let after = if k == 2 { &t[..behind.unwrap_or(2)] } else { &[] };
            let n = lay(if k == 2 { shown } else { composite }, source, after)?;
            if behind.is_none() { exec.ui_kick(n, None)?; exec.ui_wait(n)?; }
            t.push(n);
        }
        if behind.is_some() {
            for &n in &t { exec.ui_kick(n, None)? }
            for &n in &t { exec.ui_wait(n)?; }
        }
        let mut ran = Ran::default();
        for &n in &t { ran.pictures.push(exec.ui_picture(n, BYTES)?); ran.ends.push(exec.ui_ends(n)) }
        t.into_iter().for_each(|n| exec.ui_release(n));
        rounds.push(ran);
    }
    Ok(rounds.try_into().unwrap_or_else(|_| unreachable!("three rounds")))
}

/// What the rounds show. The GPU takes jobs in the order they came, so the second job always ends last: that the third waited for the FIRST too is seen by its picture alone, and by the control, where that one
/// fence held it back.
pub fn verdict([cpu, one, both]: &[Ran; 3]) -> (Vec<String>, Shown) {
    let ends = |r: &Ran| -> Option<[Ends; 3]> { r.ends.iter().copied().collect::<Option<Vec<_>>>()?.try_into().ok() };
    let after = |e: &[Ends; 3], k: usize| (e[2].ta as i64 - e[k].d3 as i64) / 1000;
    let mut out = Vec::new();
    let same = cpu.pictures.len() == 3 && one.pictures == cpu.pictures && both.pictures == cpu.pictures;
    out.push(format!("PICTURES: {}", if same { "all as with the CPU waiting" } else { "NOT as with the CPU waiting" }));
    let (Some(c), Some(b)) = (ends(one), ends(both)) else {
        out.push("ORDER: the kernel gave no times".into());
        return (out, if same { Shown::Nothing } else { Shown::WrongPicture });
    };
    out.push(format!("CONTROL behind the first alone: {} fences not done; its TA ended {} us after the first's 3D, {} us after the second's", c[2].waits, after(&c, 0), after(&c, 1)));
    out.push(format!("ORDER behind both: {} fences not done; its TA ended {} us after the first's 3D, {} us after the second's", b[2].waits, after(&b, 0), after(&b, 1)));
    let shown = if b[2].waits > 0 && (b[2].ta <= b[0].d3 || b[2].waits == 2 && b[2].ta <= b[1].d3) { Shown::DoesNotWait }
        else if !same { Shown::WrongPicture }
        // Held back by one fence alone it must have overtaken the second job, and in the last round it must have had the time to.
        else if b[2].waits == 2 && c[2].waits == 1 && c[2].ta < c[1].d3 && b[2].returned + c[2].ta.saturating_sub(c[0].d3.max(c[2].kicked)) < b[1].d3 { Shown::Waits }
        else { Shown::Nothing };
    (out, shown)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uisession::tests::at;

    /// The recorded job that the GPU always dropped, and the one with a change of the scissor less, which drew: in the split form eight words are others, all of the first state. Nothing of a recording is in git.
    #[test]
    fn a_split_job_is_the_recorded_one_but_for_eight_words() {
        let Some(root) = std::env::var_os("PVRSP").map(std::path::PathBuf::from) else { return println!("SKIP: no PVRSP") };
        let (pm4, dropped) = (root.join("ios3pm/pm4"), root.join("hybrid/dropped/iso2"));
        let Ok(mut base) = crate::iosgpu::IosBase::load_pm4(&pm4) else { return println!("SKIP: no pm4") };
        base.size = crate::uipass::TARGET;
        for (name, ends_early) in [("each16", true), ("each17", true)] {
            let Ok(recorded) = Snapshot::load_tri(&dropped.join(name)) else { return println!("SKIP: no {name}") };
            let mut whole = recorded.clone();
            crate::kickopts::table(&mut whole).unwrap();
            let (mut kicker, w) = crate::uisession::tests::kicker(&pm4, &base);
            let k = crate::uireplay::known(&mut kicker, &whole, crate::uipass::BGRA8, &mut |l| println!("{l}")).unwrap();
            assert!(k.load, "{name} loads");
            let s = load_from(&k.desc, &whole, FROM).unwrap();
            assert_eq!(s.parts, whole.parts);
            let other: Vec<u64> = s.bufs.iter().zip(&whole.bufs).flat_map(|(a, b)| a.words.iter().zip(&b.words).enumerate().filter(|(_, (x, y))| x != y).map(|(i, _)| a.va + 4 * i as u64).collect::<Vec<_>>()).collect();
            assert!(!other.is_empty() && other.iter().all(|a| (LOAD_STATE + 8..LOAD_STATE + 16).contains(a)), "only the address of the first state: {other:x?}");
            let (i, j) = s.find(LOAD_STATE, 4).unwrap();
            assert_eq!(s.bufs[i].words[j + 2] as u64 | (s.bufs[i].words[j + 3] as u64 & 0xff) << 32, FROM);
            // A second time it is no job of ours any more.
            assert!(load_from(&k.desc, &s, FROM).unwrap_err().contains("two states"));
            let short = as_recorded(&k.desc, &recorded);
            println!("KIND split {name}: {:x?}, its table ends at {:#x}, recorded {:x?}", other, k.desc.layout.geom_b, short.as_ref().map(|d| d.layout.geom_b));
            assert_eq!(short.is_ok(), ends_early);
            assert!(as_recorded(&k.desc, &whole).is_err(), "with the right table it would draw");

            // Sent: what the GPU finds at each of the three kicks.
            let (short, before) = (short.unwrap(), noise());
            let gone = load_from(&short, &recorded, FROM).unwrap();
            let mut left = Vec::new();
            split(&kicker.exec, (&k.desc, &whole), (&k.desc, &s), (&short, &gone), &before, &mut |n, l| { left.push((n, l.from.is_some_and(|f| f == before))); true }).unwrap();
            assert_eq!(left, [(0, false), (1, true), (2, true)]);
            let w = w.lock().unwrap();
            let seen = |i: usize, va: u64| at(&w.kicks[i].memory, va, BYTES);
            let own = k.desc.layout.image;
            assert_eq!(w.kicks.len(), 3);
            assert!(seen(0, own).as_ref() == Some(&before) && at(&w.kicks[0].memory, FROM, 8).is_none(), "as today, with no second buffer");
            for i in [1, 2] { assert!(seen(i, own).unwrap().iter().all(|b| *b == UNWRITTEN) && seen(i, FROM).as_ref() == Some(&before), "submit {i}") }
            // The table of the scissors ends where the vendor would end it, and in the dropped job where it was recorded, in both commands.
            let ends = |i: usize| [&w.kicks[i].ta[0x50..0x54], &w.kicks[i].d3[0xa0..0xa4]].map(|b| u32::from_le_bytes(b.try_into().unwrap()));
            assert_eq!([ends(0), ends(1), ends(2)], [[0x11_f180; 2], [0x11_f180; 2], [0x11_f100; 2]]);
            // It ends there where it is told to.
            drop(w);
            let (kicker, w) = crate::uisession::tests::kicker(&pm4, &base);
            split(&kicker.exec, (&k.desc, &whole), (&k.desc, &s), (&short, &gone), &before, &mut |n, _| n < 1).unwrap();
            assert_eq!(w.lock().unwrap().kicks.len(), 2);
            // Nobody else sends such a job: not a session that was not told, not with another end, and nobody says it later or twice.
            let (kicker, w) = crate::uisession::tests::kicker(&pm4, &base);
            let send = |d: &Desc| kicker.exec.ui_lay(&Job { desc: d, snap: &recorded, fill: Some(UNWRITTEN), before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside::default() });
            kicker.exec.ui_with(crate::uifence::settings(Wait::Cpu));
            assert!(matches!(send(&short), Err(ExecError::Region(e)) if e.starts_with("refused: ui-scissors")));
            kicker.exec.ui_let_one_be_dropped(short.layout.geom_b + 8).unwrap();
            assert!(matches!(send(&short), Err(ExecError::Region(e)) if e.starts_with("refused: ui-scissors")));
            assert!(kicker.exec.ui_let_one_be_dropped(short.layout.geom_b).is_err() && w.lock().unwrap().kicks.is_empty());
        }
    }

    /// The nine submits of the recorded composite and the display's pass: what each kick waits for, and whose target the third reads.
    #[test]
    fn the_third_job_waits_for_none_one_and_two() {
        let Some(root) = std::env::var_os("PVRSP").map(std::path::PathBuf::from) else { return println!("SKIP: no PVRSP") };
        let (pm4, out) = (root.join("ios3pm/pm4"), root.join("hybrid/shadow1/out"));
        let Ok(mut base) = crate::iosgpu::IosBase::load_pm4(&pm4) else { return println!("SKIP: no pm4") };
        base.size = crate::uipass::TARGET;
        let (Ok(mut job), Ok(display)) = (Snapshot::load_tri(&out.join("turn4/smelt-ui/equal-3")), Snapshot::load_tri(&out.join("own4/smelt-ui/equal-1"))) else { return println!("SKIP: no recorded jobs") };
        crate::kickopts::table(&mut job).unwrap();
        let mut say = |l: String| println!("{l}");
        let (mut kicker, w) = crate::uisession::tests::kicker(&pm4, &base);
        let k = crate::uireplay::known(&mut kicker, &job, crate::uipass::BGRA8, &mut say).filter(|k| k.load).unwrap();
        let shown = crate::uireplay::second(&mut kicker, &display, &mut say).unwrap();
        let before = noise();
        let rounds = wait(&kicker.exec, &Link { desc: &k.desc, job: &job, source: None, before: Some(&before) }, &Link { desc: &shown.desc, job: &shown.job, source: Some(shown.va), before: None }).unwrap();
        assert!(rounds.iter().all(|r| r.pictures.len() == 3 && r.ends.len() == 3));
        let w = w.lock().unwrap();
        let after: Vec<Vec<usize>> = w.kicks.iter().map(|k| k.after.clone()).collect();
        assert_eq!(after, [vec![], vec![], vec![], vec![], vec![], vec![3], vec![], vec![], vec![6, 7]]);
        for i in [2, 5, 8] { assert!(at(&w.kicks[i].memory, shown.va, BYTES).is_some(), "submit {i} reads a target") }
        println!("KIND nine submits: {after:?}");
    }

    const K: usize = BYTES / 4;
    fn painted(f: impl Fn(usize) -> Option<[u8; 4]>, under: &[u8]) -> Vec<u8> { under.as_chunks::<4>().0.iter().enumerate().flat_map(|(i, p)| f(i).unwrap_or(*p)).collect() }

    #[test]
    fn each_submit_is_judged_by_its_own_buffer() {
        let before = noise();
        assert!(!before.as_chunks::<4>().0.contains(&[UNWRITTEN; 4]) && before.as_chunks::<4>().0.windows(2).filter(|p| p[0] == p[1]).count() < 5);
        let draws = |i: usize| (i < K / 2).then_some([1, 2, 3, 255]);
        let filling = vec![UNWRITTEN; BYTES];
        let today = painted(draws, &before);
        let of = |n: usize, picture: &[u8], from: Option<&[u8]>| judge(n, &before, &today, &Left { picture: picture.to_vec(), from: from.map(<[u8]>::to_vec), ends: None });
        assert_eq!((of(0, &today, None).1, of(0, &before, None).1), (Judged::Right, Judged::Nothing));
        assert_eq!(of(0, &painted(|_| Some([0; 4]), &before), None).1, Judged::Nothing, "nothing of the loaded picture is left");
        assert_eq!(of(1, &today, Some(&before)).1, Judged::Right);
        // Its own buffer loaded; dropped; one pixel; and the first buffer written to.
        let own = of(1, &painted(draws, &filling), Some(&before));
        assert!(own.1 == Judged::Wrong && own.0.contains("loaded the buffer it stores to"), "{}", own.0);
        let none = of(1, &filling, Some(&before));
        assert!(none.1 == Judged::Wrong && none.0.contains("nothing was drawn"), "{}", none.0);
        assert_eq!(of(1, &painted(|i| (i == 7).then_some([9; 4]), &today), Some(&before)).1, Judged::Wrong);
        assert_eq!((of(1, &today, Some(&today)).1, of(2, &filling, Some(&today)).1), (Judged::Wrong, Judged::Wrong));
        assert_eq!((of(2, &filling, Some(&before)).1, of(2, &today, Some(&before)).1), (Judged::Right, Judged::Wrong));
        assert_eq!(of(2, &painted(|i| (i == 7).then_some([9; 4]), &filling), Some(&before)).1, Judged::Wrong);
    }

    #[test]
    fn the_third_must_be_seen_to_wait_for_both() {
        // (kicked, returned, TA, 3D, fences), in us.
        let ran = |p: [u8; 3], e: [(u64, u64, u64, u64, usize); 3]| Ran { pictures: p.iter().map(|&x| vec![x; 4]).collect(),
            ends: e.iter().map(|e| Some(Ends { kicked: 1000 * e.0, returned: 1000 * e.1, ta: 1000 * e.2, d3: 1000 * e.3, waits: e.4 })).collect() };
        let two = [(0, 30, 200, 900, 0), (40, 60, 400, 1700, 0)];
        let round = |third| ran([1, 1, 2], [two[0], two[1], third]);
        let (cpu, one, both) = (round((3000, 3030, 3200, 3400, 0)), round((70, 90, 950, 2000, 1)), round((70, 90, 1750, 2000, 2)));
        let of = |a: &Ran, b: &Ran| verdict(&[Ran { pictures: cpu.pictures.clone(), ends: cpu.ends.clone() }, Ran { pictures: a.pictures.clone(), ends: a.ends.clone() }, Ran { pictures: b.pictures.clone(), ends: b.ends.clone() }]).1;
        assert_eq!(of(&one, &both), Shown::Waits);
        // The second fence was lost; or both were.
        assert_eq!([of(&one, &round((70, 90, 950, 2000, 2))), of(&one, &round((70, 90, 500, 2000, 2)))], [Shown::DoesNotWait; 2]);
        // One was done before the kick; the control did not overtake; it was given to the kernel too late; no times.
        assert_eq!([of(&one, &round((950, 970, 1750, 2000, 1))), of(&both, &both), of(&round((70, 90, 1800, 2000, 1)), &both), of(&one, &round((1600, 1690, 1750, 2000, 2)))], [Shown::Nothing; 4]);
        assert_eq!(of(&one, &Ran { ends: vec![None; 3], pictures: both.pictures.clone() }), Shown::Nothing);
        assert_eq!(of(&one, &ran([1, 1, 3], [two[0], two[1], (70, 90, 1750, 2000, 2)])), Shown::WrongPicture);
    }
}
