//! Could the job of an earlier frame be drawn again with other words in its buffers? Counted for the log, and nothing else is done with it: for every pass that was drawn (by copies, in a
//! turn, dry or not) how it differs from the last ones of its shape and size, and how many bytes of its buffers do. A job is built from the pass's [`Plan`] and its buffers' bytes, which are
//! copied into memory of ours: so which of iOS's buffers they came from makes no difference to it, only how long each is and where in it a draw's bindings begin.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::time::Instant;

use crate::uilive::Plan;
use crate::uipass::Draw;

/// So many earlier passes of a shape are compared with: iOS may draw two or three in turn.
const LAST: usize = 4;
/// The shapes told apart, and the most bytes of buffers kept of a pass; what is past them is counted without.
const SHAPES: usize = 24;
const BYTES: usize = 4 << 20;
/// The passes of a shape whose bytes and times are kept for the medians.
const SAMPLES: usize = 2000;

/// In what `p` is not as `q` was. Empty: the same job, but for the buffers' bytes. With another number of draws or other pipelines the rest is not looked at.
pub fn differs(p: &Plan, q: &Plan) -> BTreeSet<&'static str> {
    let mut d = BTreeSet::new();
    let mut say = |other: bool, what: &'static str| { if other { d.insert(what); } };
    say((p.width, p.height, p.level, p.format, p.load, p.undefined) != (q.width, q.height, q.level, q.format, q.load, q.undefined), "target");
    say(p.clear != q.clear, "clear colour");
    let pipelines = p.pipelines.len() != q.pipelines.len() || p.pipelines.iter().zip(&q.pipelines).any(|(a, b)| !Arc::ptr_eq(a, b) && a != b);
    let draws = p.draws.len() != q.draws.len();
    say(draws, "number of draws");
    say(pipelines, "pipelines");
    if draws || pipelines { return d }
    let ids = |p: &Plan| p.textures.iter().map(|t| t.0).collect::<Vec<_>>();
    let rest = |p: &Plan| p.textures.iter().map(|t| (t.1, t.2)).zip(p.levels.iter().copied()).collect::<Vec<_>>();
    say(p.textures.len() != q.textures.len() || rest(p) != rest(q), "a texture's word, swizzle or levels");
    say(ids(p) != ids(q), "which texture");
    say(p.samplers != q.samplers, "sampler");
    say(p.buffers.len() != q.buffers.len(), "number of buffers");
    let any = |f: &dyn Fn(&Draw, &Draw) -> bool| p.draws.iter().zip(&q.draws).any(|(a, b)| f(a, b));
    let count = |d: &Draw| (d.topology, d.count, d.instances, d.first, d.base_vertex, d.index.map(|x| x.1));
    say(any(&|a, b| a.pipe != b.pipe), "a draw's pipeline");
    say(any(&|a, b| a.scissor != b.scissor), "scissor");
    say(any(&|a, b| a.viewport != b.viewport), "viewport");
    say(any(&|a, b| count(a) != count(b)), "a draw's count");
    say(any(&|a, b| a.textures != b.textures || a.samplers != b.samplers), "a draw's textures");
    // Where a binding begins, and which of the pass's buffers it names, by their order.
    say(any(&|a, b| a.buffers != b.buffers || a.index.map(|x| x.0) != b.index.map(|x| x.0)), "where in a buffer");
    d
}

/// Bytes, by words, in which buffers of the same lengths differ. None: other lengths.
fn bytes(a: &[Arc<Vec<u8>>], b: &[Arc<Vec<u8>>]) -> Option<usize> {
    if a.len() != b.len() || a.iter().zip(b).any(|(a, b)| a.len() != b.len()) { return None }
    let of = |a: &Vec<u8>, b: &Vec<u8>| if a == b { 0 } else { a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a != b).map(|(a, _)| a.len()).sum::<usize>() };
    Some(a.iter().zip(b).map(|(a, b)| of(a, b)).sum())
}

/// A pass and its buffers' bytes, if they are few.
type Drawn = (Plan, Option<Vec<Arc<Vec<u8>>>>);

#[derive(Default)]
struct One {
    last: VecDeque<Drawn>,
    seen: u64,
    /// Like the last one; like one of the last [`LAST`]; with buffers of the same lengths, too.
    as_last: u64,
    as_one: u64,
    long: u64,
    /// Of the others: in what they are not like the nearest of the last.
    not: BTreeMap<String, u64>,
    /// Bytes that differ from the nearest, and all.
    other: Vec<usize>,
    all: Vec<usize>,
    /// Microseconds of comparing the plans, and the bytes.
    plan_us: Vec<usize>,
    bytes_us: Vec<usize>,
}

fn median(v: &[usize]) -> (usize, usize) {
    let mut v = v.to_vec();
    v.sort_unstable();
    v.get(v.len() / 2).map_or((0, 0), |m| (*m, v[(v.len() * 95 / 100).min(v.len() - 1)]))
}

#[derive(Default)]
pub struct Likes(BTreeMap<(String, u32, u32), One>);

impl Likes {
    /// A pass was drawn from `p` and these bytes.
    pub fn see(&mut self, p: &Plan, buffers: &[Arc<Vec<u8>>]) {
        let key = (p.shape.clone(), p.width, p.height);
        if !self.0.contains_key(&key) && self.0.len() >= SHAPES { return }
        let one = self.0.entry(key).or_default();
        let us = |at: Instant| at.elapsed().as_micros() as usize;
        let at = Instant::now();
        let how: Vec<BTreeSet<&'static str>> = one.last.iter().map(|(q, _)| differs(p, q)).collect();
        let plan_us = us(at);
        one.seen += 1;
        if let Some(near) = (0..how.len()).min_by_key(|&k| (how[k].len(), k)) {
            one.as_last += how[0].is_empty() as u64;
            one.as_one += how[near].is_empty() as u64;
            if !how[near].is_empty() {
                *one.not.entry(how[near].iter().copied().collect::<Vec<_>>().join(" + ")).or_default() += 1;
            }
            let at = Instant::now();
            let other = one.last[near].1.as_ref().and_then(|b| bytes(buffers, b));
            if one.plan_us.len() < SAMPLES {
                one.plan_us.push(plan_us);
                if let Some(n) = other {
                    one.other.push(n);
                    one.all.push(buffers.iter().map(|b| b.len()).sum());
                    one.bytes_us.push(us(at));
                }
            }
            one.long += (how[near].is_empty() && other.is_some()) as u64;
        }
        let few = buffers.iter().map(|b| b.len()).sum::<usize>() <= BYTES;
        one.last.push_front((p.clone(), few.then(|| buffers.to_vec())));
        one.last.truncate(LAST);
    }

    /// A line for each shape, those drawn most first.
    pub fn lines(&self) -> Vec<String> {
        let mut v: Vec<_> = self.0.iter().filter(|(_, o)| o.seen > 1).collect();
        v.sort_by_key(|(_, o)| std::cmp::Reverse(o.seen));
        v.iter().take(8).map(|((shape, w, h), o)| {
            let mut not: Vec<_> = o.not.iter().collect();
            not.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
            let not: Vec<_> = not.iter().take(6).map(|(k, n)| format!("{k} {n}")).collect();
            format!("again: {w}x{h} {shape}: {} drawn, as the last {}, as one of the last {LAST} {}, with buffers as long {}; not: {}; buffer bytes that differ {:?} of {:?}, us to compare the pass {:?}, the bytes {:?} (median, 95 %)",
                o.seen, o.as_last, o.as_one, o.long, if not.is_empty() { "-".into() } else { not.join("; ") }, median(&o.other), median(&o.all), median(&o.plan_us), median(&o.bytes_us))
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uilive::tests::{fixed, record, sampled};

    #[test]
    fn what_differs_has_a_name_and_the_nearest_counts() {
        let Some((p, _)) = fixed() else { return println!("SKIP: no grabs") };
        let one = crate::uilive::plan(&record(&p, 100, 36, vec![]), sampled).unwrap();
        let with = |f: &dyn Fn(&mut Plan)| { let mut q = one.clone(); f(&mut q); q };
        let names = |q: &Plan| differs(q, &one).into_iter().collect::<Vec<_>>();
        assert!(names(&one).is_empty());
        // The job has copies of the bytes: which of iOS's buffers they came from is nothing to it.
        assert!(names(&with(&|q| q.buffers.iter_mut().for_each(|b| *b += 100))).is_empty());
        let icon = with(&|q| q.textures[0].0 += 1);
        assert_eq!(names(&icon), ["which texture"]);
        assert_eq!(names(&with(&|q| q.textures[0].1 ^= 1)), ["a texture's word, swizzle or levels"]);
        assert_eq!(names(&with(&|q| q.draws[1].scissor.x += 1)), ["scissor"]);
        assert_eq!(names(&with(&|q| q.draws[1].buffers.values_mut().next().unwrap().offset += 64)), ["where in a buffer"]);
        assert_eq!(names(&with(&|q| { q.draws[0].count = 3; q.clear[0] ^= 1 })), ["a draw's count", "clear colour"]);
        assert_eq!(names(&with(&|q| { q.draws.pop(); q.textures[0].0 += 1 })), ["number of draws"]);

        let bufs = |x: u8| vec![Arc::new(vec![x; 64]), Arc::new(vec![7; 32])];
        let mut l = Likes::default();
        // Two in turn: each is like the one before the last.
        for (q, x) in [(&one, 1), (&icon, 1), (&one, 2), (&icon, 1)] { l.see(q, &bufs(x)) }
        let o = l.0.values().next().unwrap();
        assert_eq!((o.seen, o.as_last, o.as_one, o.long), (4, 0, 2, 2));
        assert_eq!((o.not.clone(), o.other.clone(), o.all.clone()), ([("which texture".to_string(), 1)].into(), vec![0, 64, 0], vec![96; 3]));
        // Like the last, with longer buffers: another job.
        l.see(&icon, &[Arc::new(vec![1; 128]), Arc::new(vec![7; 32])]);
        let o = l.0.values().next().unwrap();
        assert_eq!((o.seen, o.as_last, o.as_one, o.long, o.other.len()), (5, 1, 3, 2, 3));
        let line = &l.lines()[0];
        assert!(line.starts_with("again: 100x36 ") && line.contains(": 5 drawn, as the last 1, as one of the last 4 3, with buffers as long 2; not: which texture 1; buffer bytes that differ (0, 64) of (96, 96)"), "{line}");
    }
}
