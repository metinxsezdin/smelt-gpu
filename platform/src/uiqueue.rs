//! What `uilive`'s thread does next. A pass in hand goes before any compile: its copies are held, and no other pass is taken until it is done.
//! Of the pipelines asked for, those kept from an earlier run go first (they cost no scratch draw), then the one that alone holds up the most
//! passes, then the one that holds up the most with others.
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use reims_vgpu_vulkan::offload::RecPipeline;

struct Asked {
    pipeline: Arc<RecPipeline>,
    /// Passes that waited for it: for it alone, and in all.
    alone: u64,
    all: u64,
    /// Whether an earlier run left its compile; None: not looked at yet.
    kept: Option<bool>,
}

#[derive(Default)]
pub struct Queue(Vec<Asked>);

impl Queue {
    pub fn ask(&mut self, p: &Arc<RecPipeline>) {
        if !self.0.iter().any(|a| Arc::ptr_eq(&a.pipeline, p)) {
            self.0.push(Asked { pipeline: Arc::clone(p), alone: 0, all: 0, kept: None });
        }
    }

    /// A pass waits for those of its pipelines that are in the queue.
    pub fn waits(&mut self, pipelines: &[Arc<RecPipeline>]) {
        let mut held: Vec<&mut Asked> = self.0.iter_mut().filter(|a| pipelines.iter().any(|p| Arc::ptr_eq(p, &a.pipeline) || *p == a.pipeline)).collect();
        let alone = held.len() == 1;
        for a in &mut held {
            a.all += 1;
            a.alone += alone as u64;
        }
    }

    /// Those of which it is not known whether an earlier run left them: to be looked at without holding what guards the queue.
    pub fn unknown(&self) -> Vec<Arc<RecPipeline>> {
        self.0.iter().filter(|a| a.kept.is_none()).map(|a| Arc::clone(&a.pipeline)).collect()
    }

    pub fn known(&mut self, kept: Vec<(Arc<RecPipeline>, Option<bool>)>) {
        for (p, k) in kept {
            if let Some(a) = self.0.iter_mut().find(|a| Arc::ptr_eq(&a.pipeline, &p)) {
                a.kept = k;
            }
        }
    }

    /// The next to compile, out of the queue. Of equals the first asked for.
    pub fn next(&mut self) -> Option<Arc<RecPipeline>> {
        let rank = |a: &Asked| (a.kept == Some(true), a.alone, a.all);
        let mut best = 0;
        for i in 1..self.0.len() {
            if rank(&self.0[i]) > rank(&self.0[best]) {
                best = i;
            }
        }
        (!self.0.is_empty()).then(|| self.0.remove(best).pipeline)
    }
}

/// The next message: all that have come are taken in, and the first that is `urgent` goes before the others. None: the senders are gone.
pub fn next<M>(from: &Receiver<M>, held: &mut VecDeque<M>, urgent: impl Fn(&M) -> bool) -> Option<M> {
    next_or(from, held, urgent, None)
}

/// [`next`]; whenever none has come for so long, the function is called.
pub fn next_or<M>(from: &Receiver<M>, held: &mut VecDeque<M>, urgent: impl Fn(&M) -> bool, idle: Option<(std::time::Duration, &dyn Fn())>) -> Option<M> {
    use std::sync::mpsc::RecvTimeoutError;
    while held.is_empty() {
        match idle {
            None => held.push_back(from.recv().ok()?),
            Some((long, idle)) => match from.recv_timeout(long) {
                Ok(m) => held.push_back(m),
                Err(RecvTimeoutError::Timeout) => idle(),
                Err(RecvTimeoutError::Disconnected) => return None,
            },
        }
    }
    held.extend(from.try_iter());
    let i = held.iter().position(urgent).unwrap_or(0);
    held.remove(i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(n: u64) -> Arc<RecPipeline> {
        Arc::new(RecPipeline { raster_sample_count: n, ..Default::default() })
    }

    #[test]
    fn what_holds_up_the_most_passes_goes_first() {
        let v: Vec<_> = (0..5).map(p).collect();
        let mut q = Queue::default();
        v.iter().for_each(|p| q.ask(p));
        q.ask(&v[0]);
        // 1 and 2 hold up three passes together, 3 one pass alone; 4 is kept. A pass may name an equal pipeline that is another object.
        for _ in 0..3 {
            q.waits(&[p(1), v[2].clone()]);
        }
        q.waits(&[v[3].clone(), p(77)]);
        let u = q.unknown();
        q.known(u.into_iter().map(|p| { let k = Some(p.raster_sample_count == 4); (p, k) }).collect());
        assert!(q.unknown().is_empty());
        let order: Vec<_> = std::iter::from_fn(|| q.next()).map(|p| p.raster_sample_count).collect();
        assert_eq!(order, [4, 3, 1, 2, 0]);
    }

    #[test]
    fn a_pass_goes_before_compiles() {
        let (to, from) = std::sync::mpsc::channel();
        for m in ["compile 1", "compile 2", "pass 1", "compile 3"] {
            to.send(m).unwrap();
        }
        let mut held = VecDeque::new();
        let urgent = |m: &&str| m.starts_with("pass");
        let mut got = vec![next(&from, &mut held, urgent).unwrap(), next(&from, &mut held, urgent).unwrap()];
        to.send("pass 2").unwrap();
        drop(to);
        got.extend(std::iter::from_fn(|| next(&from, &mut held, urgent)));
        assert_eq!(got, ["pass 1", "compile 1", "pass 2", "compile 2", "compile 3"]);
    }
}
