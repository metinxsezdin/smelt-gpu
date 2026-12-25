//! The first dry turns of every shape whose buffers our GPU reads where iOS wrote them (`uirings`) are held against copies: the job in memory of ours is made of iDroid's copy of the same buffers
//! (`uishared::into_against`). Without that a dry turn holds such a job against itself, and bytes that are wrong in place are wrong in both pictures.
//!
//! A shape of which no turn was held so is **not shown**, whatever its other turns say. These turns make two jobs and look at the buffers three times, so none of them says anything about time.

use super::Difference;
use crate::uishared::{Bytes, Loaded};

/// So many of each shape and size: the first ones.
pub const FIRST: u32 = 20;

/// What came of those of one shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Against {
    /// Submitted, whatever came of it.
    pub sent: u32,
    pub equal: u32,
    pub nothing: u32,
    pub undecided: u32,
    pub different: u32,
    /// Those of `equal` whose copies were read at the commit: they speak for `SMELT_UI_EARLY` as well.
    pub equal_ahead: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Equal,
    /// Equal, and nothing to see in it: the pass changed nothing of what it loaded, or our picture has one colour.
    Nothing(&'static str),
    /// Other pixels, and the bytes in place were not all the copy's: iOS wrote meanwhile, or iDroid's copy is not what lies there. Whose fault it is is not known; harmless it is not.
    Undecided(&'static str),
    /// Other pixels, and the CPU found the copy's bytes in place before and after: the GPU read something else.
    Different,
}

pub fn judged(d: &Difference, loaded: Option<Loaded>, b: &Bytes) -> Said {
    match (d.pixels, loaded) {
        (0, Some(l)) if l.changed == 0 => Said::Nothing("the pass changed nothing of what it loaded"),
        (0, None) if b.flat => Said::Nothing("the picture has one colour"),
        (0, _) => Said::Equal,
        _ if b.held() => Said::Different,
        // Before our job was sent iDroid's copy was not what lay there: iOS wrote after its commit and another commit brought that, if the copy is another one by now.
        _ if b.before.bytes > 0 && b.copy.bytes > 0 => Said::Undecided("other bytes lay there before our job was sent, and iDroid's copy has changed since"),
        _ if b.before.bytes > 0 => Said::Undecided("other bytes lay there before our job was sent, and iDroid's copy is still the same"),
        _ => Said::Undecided("the bytes changed while our job ran"),
    }
}

impl Against {
    /// Whether the next one is to be held against copies.
    pub fn due(of: Option<&Against>) -> bool { of.is_none_or(|a| a.sent < FIRST) }

    /// Counts one, and says it: the words behind `submit N: turn: `, which `$PVRSP/hybrid/sources/cpu2/cpu2.py` reads.
    pub fn add(&mut self, said: &Said, d: &Difference, b: &Bytes, of: &str) -> String {
        self.sent += 1;
        let what = match said {
            Said::Equal => { self.equal += 1; self.equal_ahead += b.ahead as u32; "EQUAL".to_string() }
            Said::Nothing(why) => { self.nothing += 1; format!("SAYS NOTHING ({why})") }
            Said::Undecided(why) => { self.undecided += 1; format!("DIFFERENT, NOT KNOWN WHY ({why}; {d:?})") }
            Said::Different => { self.different += 1; format!("DIFFERENT, OURS (the copy's bytes lay there before and after; {d:?})") }
        };
        let at = |a: &crate::uishared::Apart| a.first.map_or("none".into(), |(i, k)| format!("{} from buffer {i} byte {k:#x}", a.bytes));
        format!("IN PLACE AGAINST COPIES{}: {what}; {} of {FIRST} of {of}; bytes that are not the copy's: before {}, after {}, the copy itself {}", if b.ahead { " READ AT THE COMMIT" } else { "" }, self.sent, at(&b.before), at(&b.after), at(&b.copy))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uishared::Apart;

    #[test]
    fn a_picture_that_differs_is_ours_only_if_the_bytes_held() {
        let (same, other) = (Difference::default(), Difference { pixels: 3, ..Difference::default() });
        let some = Apart { bytes: 2, first: Some((1, 16)) };
        let b = |before, after, copy| Bytes { before, after, copy, flat: false, ahead: false };
        let (held, none) = (Bytes::default(), Apart::default());
        let load = |changed| Some(Loaded { changed, dropped: false });
        assert_eq!(judged(&other, load(9), &held), Said::Different);
        // An image that is what the pass loaded may be one whose job found no triangles in place: no less different.
        assert_eq!(judged(&other, Some(Loaded { changed: 3, dropped: true }), &held), Said::Different);
        // Only the copy changed, and not what lies there: still ours.
        assert_eq!(judged(&other, load(9), &b(none, none, some)), Said::Different);
        for (x, why) in [(b(some, some, none), "still the same"), (b(some, some, some), "has changed since"), (b(some, none, none), "still the same"), (b(none, some, none), "while our job ran"), (b(none, some, some), "while our job ran")] {
            assert!(matches!(judged(&other, load(9), &x), Said::Undecided(w) if w.contains(why)), "{x:?}");
            // Equal pictures are equal, whatever iOS wrote into the rest of its buffer.
            assert_eq!(judged(&same, load(9), &x), Said::Equal);
        }
        assert!(matches!(judged(&same, load(0), &held), Said::Nothing(_)) && matches!(judged(&same, None, &Bytes { flat: true, ..held }), Said::Nothing(_)));
        assert_eq!(judged(&same, None, &held), Said::Equal);

        let mut a = Against::default();
        for (d, x) in [(same, Bytes { ahead: true, ..held }), (other, b(none, some, none)), (other, held), (same, held)] {
            let said = judged(&d, load(9), &x);
            println!("LINE turn: {}", a.add(&said, &d, &x, "100x36 a+b load"));
        }
        assert!(Against::due(None) && Against::due(Some(&Against { sent: FIRST - 1, ..a })) && !Against::due(Some(&Against { sent: FIRST, ..a })));
        assert_eq!(a, Against { sent: 4, equal: 2, undecided: 1, different: 1, nothing: 0, equal_ahead: 1 });
        let undecided = a.add(&judged(&other, load(9), &b(some, some, none)), &other, &b(some, some, none), "x");
        assert!(undecided.contains("DIFFERENT, NOT KNOWN WHY") && !undecided.contains("OURS") && undecided.contains("before 2 from buffer 1 byte 0x10"), "{undecided}");
    }
}
