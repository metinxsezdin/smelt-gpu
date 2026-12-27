//! Switches that can also be turned about inside one run: `1` on, `2` some jobs with and some without, each saying which in its line (` with-fast=1`). Two runs on the phone differ by its heat and by what
//! was on the screen more than by most switches (joint4, 2026-12-24: every step 1.1 to 2.1 times slower, those the switch does not touch, too); inside one run both ways have the same of either.
//!
//! What a single job can have or not is turned about by job, not every other one: a screen's passes come in a fixed order, and one of them would always get the same way. The bit is a hash of the job's
//! number, another bit for each switch, so that two of them at once can still be told apart. What takes a while to have an effect is turned about by time: blocks of [`BLOCK`] in the order off, on, on,
//! off, so that a phone that grows steadily hotter favours neither.

use std::cell::Cell;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub const BLOCK: Duration = Duration::from_secs(4);

/// By time: how many blocks ahead of the others its order is. One ahead, both still have off, on, on, off, and each of the four pairs of two such switches comes equally often.
enum By { Job(u32), Time(u64) }

pub struct Way { var: &'static str, name: &'static str, by: By, says: OnceLock<u8> }

/// `SMELT_UI_FAST` (`uipool::fast`).
pub static FAST: Way = Way { var: "SMELT_UI_FAST", name: "with-fast", by: By::Job(0), says: OnceLock::new() };
/// `SMELT_UI_KEEP` (`uikeep`).
pub static KEEP: Way = Way { var: "SMELT_UI_KEEP", name: "with-keep", by: By::Job(1), says: OnceLock::new() };
/// `SMELT_UI_CPU` and `SMELT_UI_HINT` (`cpu`).
pub static CPU: Way = Way { var: "SMELT_UI_CPU", name: "with-cpu", by: By::Time(0), says: OnceLock::new() };
pub static HINT: Way = Way { var: "SMELT_UI_HINT", name: "with-hint", by: By::Time(0), says: OnceLock::new() };
/// `SMELT_UI_EARLY` (`turn::early`) and `SMELT_UI_RINGS` (`uirings`), out of step, so that what each does can be told apart.
pub static EARLY: Way = Way { var: "SMELT_UI_EARLY", name: "with-early", by: By::Time(1), says: OnceLock::new() };
pub static RINGS: Way = Way { var: "SMELT_UI_RINGS", name: "with-rings", by: By::Time(0), says: OnceLock::new() };
/// `SMELT_UI_ROW_AHEAD` (`turn::land_row`): by row, for each has a turn of its own.
pub static ROW_AHEAD: Way = Way { var: "SMELT_UI_ROW_AHEAD", name: "with-row-ahead", by: By::Job(2), says: OnceLock::new() };

thread_local!(static JOB: Cell<u64> = const { Cell::new(0) });
// The next job was picked already ([`ahead`]).
thread_local!(static PICKED: Cell<bool> = const { Cell::new(false) });

/// splitmix64's last step.
fn mixed(n: u64) -> u64 {
    let n = n.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let n = (n ^ n >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let n = (n ^ n >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    n ^ n >> 31
}

fn blocks(since: Duration) -> u64 { (since.as_nanos() / BLOCK.as_nanos()) as u64 }

fn by_time(blocks: u64) -> bool { matches!(blocks % 4, 1 | 2) }

impl Way {
    /// Whether any job may have it: for what is set up once.
    pub fn ever(&self) -> bool { self.says() > 0 }

    fn says(&self) -> u8 {
        *self.says.get_or_init(|| std::env::var(self.var).ok().and_then(|v| v.trim().parse().ok()).filter(|v| *v < 3).unwrap_or(0))
    }

    /// Whether this thread's job has it: the same answer from one [`next_job`] to the next.
    pub fn on(&self) -> bool {
        match (self.says(), &self.by) {
            (0, _) => false,
            (1, _) => true,
            (_, By::Job(bit)) => mixed(JOB.get()) >> bit & 1 == 1,
            (_, By::Time(ahead)) => by_time(TIMED.get() + ahead),
        }
    }
}

thread_local!(static TIMED: Cell<u64> = const { Cell::new(0) });

/// The ways of the job that begins next, for who asks before its [`next_job`]: that one finds them as they are here.
pub fn ahead() {
    static START: OnceLock<Instant> = OnceLock::new();
    JOB.set(JOB.get() + 1);
    TIMED.set(blocks(START.get_or_init(Instant::now).elapsed()));
    PICKED.set(true);
}

/// A job of this thread's begins: which of the switches that are turned about it has.
pub fn next_job() -> impl Iterator<Item = (&'static str, bool)> {
    if !PICKED.get() { ahead() }
    PICKED.set(false);
    [&FAST, &KEEP, &CPU, &HINT, &EARLY, &RINGS, &ROW_AHEAD].into_iter().filter(|w| w.says() == 2).map(|w| (w.name, w.on()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn way(says: u8, by: By) -> Way { Way { var: "", name: "", by, says: OnceLock::from(says) } }

    /// Half of the jobs have it, of any that come in a fixed rhythm too, and the second switch's half is not the first's; what is on or off is so for every job.
    #[test]
    fn each_way_gets_half_of_every_kind_of_job() {
        let (a, b) = (way(2, By::Job(0)), way(2, By::Job(1)));
        let mut n = std::collections::BTreeMap::<(u64, bool, bool), u32>::new();
        for job in 0..20_000 {
            JOB.set(job);
            assert!(a.on() == a.on() && !way(0, By::Job(0)).on() && way(1, By::Job(0)).on() && way(1, By::Time(0)).on());
            *n.entry((job % 10, a.on(), b.on())).or_default() += 1;
        }
        assert!(n.len() == 40 && n.values().all(|n| (430..570).contains(n)), "{n:?}");
        let order: Vec<bool> = (0..8).map(|i| by_time(blocks(BLOCK * i + BLOCK / 2))).collect();
        assert_eq!(order, [false, true, true, false, false, true, true, false]);
        // Two that are out of step: every pair as often as any other.
        let (c, d) = (way(2, By::Time(0)), way(2, By::Time(1)));
        let mut pairs = std::collections::BTreeMap::<(bool, bool), u32>::new();
        for block in 0..16 {
            TIMED.set(block);
            *pairs.entry((c.on(), d.on())).or_default() += 1;
        }
        assert_eq!(pairs.into_values().collect::<Vec<_>>(), [4; 4]);
        // None is turned about here: nothing is said, and a job is counted all the same.
        let was = JOB.get();
        assert_eq!((next_job().count(), JOB.get()), (0, was + 1));
        // Asked for ahead: the job that begins then is that one, and the next another.
        ahead();
        let picked = (JOB.get(), TIMED.get());
        assert_eq!((next_job().count(), (JOB.get(), TIMED.get()), picked.0), (0, picked, was + 2));
        assert_eq!((next_job().count(), JOB.get()), (0, was + 3));
        assert!(way(2, By::Time(0)).ever() && way(1, By::Time(0)).ever() && !way(0, By::Time(0)).ever());
    }
}
