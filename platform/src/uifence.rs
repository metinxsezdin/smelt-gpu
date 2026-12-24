//! Does a kick wait for another job's fence on the GPU's side (`smelt_kmd::Fence::after`, pvr/GFX-NOTES.md "Making a kick wait")? A chain of recorded jobs, each sampling
//! the target of the one before it, sent by the UI session (`uisession`), with iOS shut down (`examples/ui_fence.rs`).
//!
//! The picture alone does not tell: the GPU may take the jobs in the order they came, waiting or not. The kernel's times do. A job's TA cannot end before what it
//! waits for has ended; without waiting it can, while the 3D before it still runs. So the chain is sent up to three times: each job after the one before it was seen
//! done ([`Wait::Cpu`]: the pictures to compare with), all at once with the fences ([`Wait::Gpu`]), and, as the control, all at once without ([`Wait::None`]).

use smelt_cmd::desc::Desc;
use smelt_cmd::snap::Snapshot;

use crate::iosgpu::UNWRITTEN;
use crate::pvrexec::{ExecError, PvrExecutor};
use crate::uireplay::{BYTES, PAGES, ROW};
use crate::uisession::{Beside, Ends, Job, Settings, Source};

/// One job of the chain. `source`: where the target of the one before it goes; None for the first.
pub struct Link<'a> {
    pub desc: &'a Desc,
    pub job: &'a Snapshot,
    pub source: Option<u64>,
    /// The earlier picture of a pass that loads: rows of 3120 bytes.
    pub before: Option<&'a [u8]>,
    /// It draws into this dma-buf, whole and as large as the target, not into the session's memory: for another driver to read. Its picture is not among [`Ran::pictures`] (empty).
    pub into: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    Cpu,
    Gpu,
    /// Not at all: the second may read a picture that is not drawn yet. Nothing is damaged by that.
    None,
}

/// The most jobs of a chain, and the session's slots. The jobs after the sixth wait here for a slot, so they mostly come too late to overlap: they show the pictures of a
/// longer chain, hardly the waiting.
pub const LINKS: usize = 10;
const SLOTS: usize = 6;

/// The session's settings for a way of waiting. Nothing of the environment counts.
pub fn settings(wait: Wait) -> Settings {
    Settings { slots: SLOTS, tails: true, look: false, append: false, timelines: false, fences: wait == Wait::Gpu }
}

/// What a chain gave: each job's picture, and when it was sent and ended.
#[derive(Debug, Default, PartialEq)]
pub struct Ran {
    pub pictures: Vec<Vec<u8>>,
    pub ends: Vec<Option<Ends>>,
}

/// How many submits [`run`] makes of `links` jobs.
pub fn submits(links: usize, wait: Wait) -> usize {
    links + if wait == Wait::Cpu { 0 } else { links.min(SLOTS) }
}

/// Sends the chain once. `exec` must be new: it gets a session of [`settings`]. After an error nothing more may be sent by it.
///
/// A slot takes milliseconds to make and its first job to write, far longer than a job runs. So without the CPU waiting the first jobs are sent once before, one after
/// the other, and then laid out all, before the first of them is kicked: the kicks follow each other as fast as the calls allow.
pub fn run(exec: &PvrExecutor, links: &[Link], wait: Wait) -> Result<Ran, ExecError> {
    run_with(exec, links, wait, &mut |_, _| Ok(()))
}

/// [`run`], and `behind` is called once, right behind the last kick of the chain and before anything of it is waited for but what made room, with the last job's number:
/// for another driver that is to wait for its fence ([`PvrExecutor::ui_fence`]). Its error is the end, as any other.
pub fn run_with(exec: &PvrExecutor, links: &[Link], wait: Wait, behind: &mut dyn FnMut(&PvrExecutor, u64) -> Result<(), ExecError>) -> Result<Ran, ExecError> {
    if links.is_empty() || links.len() > LINKS || links[0].source.is_some() || links[1..].iter().any(|l| l.source.is_none()) {
        return Err(ExecError::Region(format!("a chain of {} jobs, each but the first with a source (at most {LINKS})", links.len())));
    }
    exec.ui_with(settings(wait));
    let lay = |l: &Link, last: Option<u64>, wait: Wait| -> Result<u64, ExecError> {
        let after: Vec<u64> = last.into_iter().filter(|_| wait != Wait::None).collect();
        exec.ui_lay(&Job { desc: l.desc, snap: l.job, fill: l.into.is_none().then_some(UNWRITTEN), before: l.before.map(|b| (b, ROW, l.desc.target.row_pitch() as usize)), after: &after, anew: false,
            changes: None, source: l.source.zip(last).map(|(va, job)| Source { va, len: PAGES, job }), onto: None, unordered: wait == Wait::None, beside: Beside { into: l.into, ..Default::default() } })
    };
    if wait != Wait::Cpu {
        let mut held: Vec<u64> = Vec::new();
        // One with a target of another's has a slot of its own kind, made as it is laid out, before the first kick.
        for l in links.iter().take(SLOTS).filter(|l| l.into.is_none()) {
            let t = lay(l, held.last().copied(), Wait::Cpu)?;
            exec.ui_kick(t, None)?;
            exec.ui_wait(t)?;
            held.push(t);
        }
        held.into_iter().for_each(|t| exec.ui_release(t));
    }
    let mut ran = Ran::default();
    let mut flying: std::collections::VecDeque<u64> = Default::default();
    let mut foreign = links.iter().map(|l| l.into.is_some());
    let mut take = |flying: &mut std::collections::VecDeque<u64>| -> Result<(), ExecError> {
        let Some(t) = flying.pop_front() else { return Ok(()) };
        exec.ui_wait(t)?;
        ran.pictures.push(if foreign.next() == Some(true) { Vec::new() } else { exec.ui_picture(t, BYTES)? });
        ran.ends.push(exec.ui_ends(t));
        exec.ui_release(t);
        Ok(())
    };
    // The first of them laid out and then kicked; the others as slots come free.
    let first = links.len().min(SLOTS);
    let mut last = None;
    for l in &links[..first] {
        let t = lay(l, last, wait)?;
        flying.push_back(t);
        last = Some(t);
    }
    for &t in &flying {
        exec.ui_kick(t, None)?;
    }
    for l in &links[first..] {
        // One slot is the composite's, one is read by the oldest job on its way, one is for this job.
        while flying.len() > SLOTS - 3 {
            take(&mut flying)?;
        }
        let t = lay(l, last, wait)?;
        exec.ui_kick(t, None)?;
        flying.push_back(t);
        last = Some(t);
    }
    if let Some(t) = last { behind(exec, t)? }
    while !flying.is_empty() {
        take(&mut flying)?;
    }
    Ok(ran)
}

/// By how much each job's TA ended after the 3D of the one before it, in microseconds: below 0, it did not wait. None where the kernel gave no time.
pub fn margins(r: &Ran) -> Vec<Option<i64>> {
    r.ends.windows(2).map(|w| Some((w[1]?.ta as i64 - w[0]?.d3 as i64) / 1000)).collect()
}

/// Each job's times on one line, from the first kick on.
pub fn times(r: &Ran) -> Vec<String> {
    let start = r.ends.iter().flatten().map(|e| e.kicked).min().unwrap_or(0);
    let us = |t: u64| t.saturating_sub(start) / 1000;
    r.ends.iter().enumerate().map(|(i, e)| match e {
        Some(e) => format!("job {}: kick {} to {} us, fences not done {}, TA ended {} us, 3D ended {} us", i + 1, us(e.kicked), us(e.returned), e.waits, us(e.ta), us(e.d3)),
        None => format!("job {}: the kernel gave no times", i + 1),
    }).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    /// The GPU waited where nothing else can have kept the job back.
    Waits,
    /// A TA ended before what it was to wait for.
    DoesNotWait,
    /// A picture is another than with the CPU waiting.
    WrongPicture,
    /// The jobs did not overlap, so nothing was there to wait for.
    Nothing,
}

/// What the kernel's times say of job `i` (from 1 on) and the one before it. A job that came too late to overlap says nothing, though its TA ended after: so a fence that
/// was not done must have been given, and without waiting the TA must have been able to end before the 3D of the one before, by the time it takes alone (`cpu`).
/// With a control, that must have happened there; how long it took there counts too, for alone the GPU may be cold: fence1's needed 1488 us so, and 481 behind the other.
fn link(cpu: &Ran, gpu: &Ran, none: Option<&Ran>, i: usize) -> Shown {
    let of = |r: &Ran, i: usize| r.ends.get(i).copied().flatten();
    let (Some(e), Some(last), Some(alone)) = (of(gpu, i), of(gpu, i - 1), of(cpu, i)) else { return Shown::Nothing };
    if e.waits == 0 {
        return Shown::Nothing;
    }
    if e.ta <= last.d3 {
        return Shown::DoesNotWait;
    }
    let took = |e: Ends| e.ta.saturating_sub(e.kicked);
    let behind = none.map(|n| match (of(n, i), of(n, i - 1)) { (Some(e), Some(last)) if e.ta < last.d3 => Some(took(e)), _ => None });
    let least = match behind { None => took(alone), Some(Some(t)) => t.min(took(alone)), Some(None) => return Shown::Nothing };
    if e.returned + least < last.d3 { Shown::Waits } else { Shown::Nothing }
}

/// What `gpu` shows beside `cpu`, the same chain with the CPU waiting, and `none`, without waiting. One job that did not wait is enough against it, one that shows it waited for it.
pub fn verdict(cpu: &Ran, gpu: &Ran, none: Option<&Ran>) -> (Vec<String>, Shown) {
    let mut out = Vec::new();
    let wrong: Vec<usize> = cpu.pictures.iter().zip(&gpu.pictures).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| i + 1).collect();
    let same = wrong.is_empty() && cpu.pictures.len() == gpu.pictures.len();
    out.push(if same { format!("PICTURES: all {} as with the CPU waiting", gpu.pictures.len()) } else { format!("PICTURES: jobs {wrong:?} are not as with the CPU waiting") });
    let links: Vec<Shown> = (1..gpu.ends.len()).map(|i| link(cpu, gpu, none, i)).collect();
    out.push(format!("ORDER with fences: each TA ended {:?} us after the 3D before it: {links:?}", margins(gpu)));
    if let Some(n) = none {
        out.push(format!("CONTROL without: {:?} us", margins(n)));
    }
    let shown = if links.contains(&Shown::DoesNotWait) { Shown::DoesNotWait } else if !same { Shown::WrongPicture } else if links.contains(&Shown::Waits) { Shown::Waits } else { Shown::Nothing };
    (out, shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (kicked, returned, TA, 3D, fences), in us.
    fn ran(p: &[u8], ends: &[(u64, u64, u64, u64, usize)]) -> Ran {
        Ran { pictures: p.iter().map(|&x| vec![x; 4]).collect(),
            ends: ends.iter().map(|e| Some(Ends { kicked: 1000 * e.0, returned: 1000 * e.1, ta: 1000 * e.2, d3: 1000 * e.3, waits: e.4 })).collect() }
    }

    #[test]
    fn the_verdict_needs_a_fence_an_overlap_and_a_control() {
        let first = (0, 30, 200, 900, 0);
        let cpu = ran(&[1, 2], &[first, (1000, 1030, 1200, 1500, 0)]);
        let waited = ran(&[1, 2], &[first, (50, 80, 1000, 1300, 1)]);
        let none = ran(&[1, 2], &[first, (50, 80, 400, 1300, 0)]);
        let of = |g: &Ran, n: Option<&Ran>| verdict(&cpu, g, n).1;
        assert_eq!((margins(&waited), margins(&none)), (vec![Some(100)], vec![Some(-500)]));
        assert_eq!([of(&waited, Some(&none)), of(&waited, None)], [Shown::Waits; 2]);
        // fence1: the job alone came from a cold GPU. Without the control it says nothing.
        let cold = ran(&[1, 2], &[(0, 3145, 3545, 4108, 0), (26273, 27126, 27761, 29008, 0)]);
        let (free, held) = (ran(&[1, 2], &[(0, 542, 965, 1556, 0), (550, 561, 1031, 2143, 0)]), ran(&[1, 2], &[(0, 439, 841, 1482, 0), (446, 457, 1534, 2023, 1)]));
        assert_eq!([verdict(&cold, &held, Some(&free)).1, verdict(&cold, &held, None).1], [Shown::Waits, Shown::Nothing]);
        // With a fence, and not in order.
        assert_eq!(of(&ran(&[1, 2], &[first, (50, 80, 400, 1300, 1)]), Some(&none)), Shown::DoesNotWait);
        // The fence was done already, so none was given; the kick came, or came back, too late to overlap; no times; a control that did not overlap.
        assert_eq!(of(&ran(&[1, 2], &[first, (950, 980, 1150, 1300, 0)]), Some(&none)), Shown::Nothing);
        assert_eq!(of(&ran(&[1, 2], &[first, (850, 880, 1080, 1300, 1)]), Some(&none)), Shown::Nothing);
        assert_eq!(of(&ran(&[1, 2], &[first, (50, 750, 1000, 1300, 1)]), Some(&none)), Shown::Nothing);
        assert_eq!(of(&Ran { ends: vec![None; 2], ..ran(&[1, 2], &[]) }, None), Shown::Nothing);
        assert_eq!(of(&waited, Some(&waited)), Shown::Nothing);
        assert_eq!(of(&ran(&[1, 3], &[first, (50, 80, 1000, 1300, 1)]), Some(&none)), Shown::WrongPicture);
        // The control is held against its own link: the second overlapped there, the first did not.
        let three = |a: (u64, u64, u64, u64, usize), b| ran(&[1, 2, 3], &[first, a, b]);
        let (alone, g) = (three((1000, 1030, 1200, 1500, 0), (2000, 2030, 2200, 2500, 0)), three((50, 80, 1000, 1300, 1), (1250, 1280, 1500, 1700, 1)));
        assert_eq!(verdict(&alone, &g, Some(&three((950, 980, 1100, 1300, 0), (990, 1000, 1200, 1600, 0)))).1, Shown::Nothing);
        assert_eq!(times(&waited)[1], "job 2: kick 50 to 80 us, fences not done 1, TA ended 1000 us, 3D ended 1300 us");
    }
}
