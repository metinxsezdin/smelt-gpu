//! iOS's UI passes at iOS's pace (`uilive`): the time of each step of a job, and the session that keeps what every job needs.
//!
//! # The steps' times
//! [`begin`], [`lap`] and [`line`] time one job on its thread. A lap outside a job costs nothing and says nothing, so the paths this shares with the
//! screen (`pvrexec`) have theirs without a switch.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

thread_local!(static LAPS: RefCell<Option<Laps>> = const { RefCell::new(None) });

struct Laps {
    start: Instant,
    last: Instant,
    /// In the order first seen; a step that comes again adds to its first.
    steps: Vec<(&'static str, Duration)>,
}

/// A job starts on this thread; what an earlier one left unsaid is dropped.
pub fn begin() {
    let now = Instant::now();
    LAPS.set(Some(Laps { start: now, last: now, steps: Vec::with_capacity(32) }));
}

/// The step `name` ends here: it took the time since the one before it.
pub fn lap(name: &'static str) {
    LAPS.with_borrow_mut(|l| {
        let Some(l) = l else { return };
        let now = Instant::now();
        let d = now - l.last;
        l.last = now;
        match l.steps.iter_mut().find(|s| s.0 == name) {
            Some(s) => s.1 += d,
            None => l.steps.push((name, d)),
        }
    });
}

/// The job's steps in microseconds, and its end. None: no job began on this thread.
pub fn steps() -> Option<(Vec<(&'static str, u64)>, u64)> {
    let l = LAPS.take()?;
    Some((l.steps.iter().map(|(n, d)| (*n, d.as_micros() as u64)).collect(), l.start.elapsed().as_micros() as u64))
}

/// [`steps`] as one line for the log.
pub fn line() -> Option<String> {
    let (s, all) = steps()?;
    let (n, us) = (PLANS.0.load(Relaxed), PLANS.1.load(Relaxed));
    let s: Vec<String> = s.iter().map(|(n, us)| format!("{n}={us}")).collect();
    Some(format!("steps us: {} all={all}; plan={}ns mean of {n}", s.join(" "), us.checked_div(n).unwrap_or(0)))
}

/// Passes planned, and the nanoseconds that took. On iOS's own thread, so not a step of a job.
static PLANS: (AtomicU64, AtomicU64) = (AtomicU64::new(0), AtomicU64::new(0));

/// Times `f`, which decides about one pass at its end.
pub fn planned<T>(f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let r = f();
    PLANS.0.fetch_add(1, Relaxed);
    PLANS.1.fetch_add(t.elapsed().as_nanos() as u64, Relaxed);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn laps_add_up_and_end_with_the_job() {
        lap("before any job");
        assert_eq!(steps(), None);
        begin();
        lap("a");
        lap("b");
        std::thread::sleep(Duration::from_millis(3));
        lap("a");
        let (s, all) = steps().unwrap();
        assert_eq!(s.iter().map(|x| x.0).collect::<Vec<_>>(), ["a", "b"]);
        assert!(s[0].1 >= 3000 && s.iter().map(|x| x.1).sum::<u64>() <= all);
        lap("after it");
        assert_eq!(steps(), None);
    }

    /// Where the CPU's time of a job goes, on this machine: every recorded pass the old way, one connection a job, on a kernel that does nothing.
    #[cfg(feature = "hybrid")]
    #[test]
    fn the_steps_of_the_recorded_passes() {
        let Some((dir, base, pipes, passes)) = crate::uipass::tests::recorded() else { return println!("SKIP: no pm4 or grabs") };
        let (mut kicker, kicks) = crate::hybrid::tests::kicker_into(&dir, crate::uipass::tests::region());
        let mut all: Vec<(&'static str, Vec<u64>)> = Vec::new();
        let mut add = |n: &'static str, us: u64| match all.iter_mut().find(|x| x.0 == n) { Some(x) => x.1.push(us), None => all.push((n, vec![us])) };
        let mut bytes = Vec::new();
        for (_, ui) in &passes {
            begin();
            let job = crate::uipass::build(&base, &pipes, ui, None).unwrap();
            lap("build");
            let (desc, finished) = kicker.finish(&job.snap, false).map_err(|e| format!("{e:?}")).unwrap();
            lap("finish");
            crate::uipass::check(&base, &finished, &job, ui, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap();
            lap("check");
            kicker.kick_finished(&desc, &finished, None).map_err(|e| format!("{e:?}")).unwrap();
            let (s, t) = steps().unwrap();
            s.into_iter().for_each(|(n, us)| add(n, us));
            add("all", t);
            kicks.lock().unwrap().clear();
            bytes.push(4 * finished.bufs.iter().map(|b| b.words.len()).sum::<usize>());
        }
        bytes.sort();
        println!("STEPS {} passes; {:#x} bytes a job at the median, {:#x} at most", passes.len(), bytes[bytes.len() / 2], bytes[bytes.len() - 1]);
        for (n, v) in &mut all {
            v.sort();
            println!("STEPS {n:12} median {:6} us, most {:6}", v[v.len() / 2], v[v.len() - 1]);
        }
    }
}
