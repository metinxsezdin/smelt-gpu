//! Who owns a render target within a frame: Smelt or the vendor Vulkan path (replace mode).
//!
//! If one pass into a target goes through Smelt and another through the vendor path in the same
//! frame, their order and composition are not guaranteed (two queues, no shared fences). The rule
//! here is conservative and per *chain*: within one frame (between presents) passes are linked when
//! they share a colour target, when one loads a target another wrote, or when one samples a texture
//! another wrote earlier in the frame. A chain goes Smelt only if every pass in it was accepted
//! (plan/find/place OK, and in the verified-in-shadow list when one is given); otherwise the whole
//! chain goes vendor.
//!
//! Two forms:
//! * [`FrameOwner`] (buffered): record the frame's passes, decide at present. Exact, but every pass
//!   is held until present: one frame of added latency, and the hook must be able to defer the
//!   encoder's submission. The offload hook answers each pass at `endEncoding` (PassRecording's
//!   worker answer), so it can NOT hold a whole frame; this form is for offline study and tests.
//! * [`LearnedOwner`] (streaming, what the hook uses): a target is Smelt only if its chain was
//!   all-Smelt in each of the previous `n` frames (learned allow-list). Within a frame a decline,
//!   or any pass touching a non-allowed / already-vendor texture, makes that chain vendor for the
//!   rest of the frame and resets its streak. Safety: before the first vendor pass of a chain that
//!   already had Smelt passes this frame, the caller must wait for Smelt's submitted work on the
//!   chain (the "flush", [`Route::VendorAfterFlush`]); after that only the vendor path touches the
//!   chain until present, so there is exactly one Smelt -> vendor handover per chain per frame, in
//!   submission order, and never a vendor -> Smelt one (a vendor-written texture is never read or
//!   written by Smelt in the same frame). Cost: no latency in the steady state; one CPU wait on a
//!   chain's first mid-frame decline; new targets run vendor for `n` frames before Smelt takes them.

use std::collections::{HashMap, HashSet};

/// The ownership-relevant shape of one pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PassInfo {
    /// Colour attachment textures written (stored or not, the pass renders into them).
    pub targets: Vec<u64>,
    /// Colour attachment textures loaded (prior contents read).
    pub loads: Vec<u64>,
    /// Textures sampled by the pass's commands.
    pub samples: Vec<u64>,
    /// Smelt's path accepted the pass (plan/find/place OK, and verified-in-shadow if required).
    pub accepted: bool,
}

/// MTLLoadActionLoad.
const LOAD_ACTION_LOAD: u64 = 1;

#[cfg(feature = "hybrid")]
impl PassInfo {
    /// From the hook's record; `accepted` is the caller's plan/find/place (and shadow) verdict.
    pub fn from_record(rec: &reims_vgpu_vulkan::offload::PassRecord, accepted: bool) -> Self {
        use reims_vgpu_vulkan::offload::RecCmd;
        let mut p = PassInfo { accepted, ..Default::default() };
        for a in &rec.colors {
            p.targets.push(a.texture);
            if a.load == LOAD_ACTION_LOAD {
                p.loads.push(a.texture);
            }
        }
        for c in &rec.cmds {
            if let RecCmd::FragmentTexture { texture: Some(t), .. } = c {
                p.samples.push(*t);
            }
        }
        p
    }
}

impl PassInfo {
    fn textures(&self) -> impl Iterator<Item = u64> + '_ {
        self.targets.iter().chain(&self.loads).chain(&self.samples).copied()
    }
}

/// Where a pass goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Smelt,
    Vendor,
    /// Vendor, but Smelt already ran passes of this chain this frame: wait for them first.
    VendorAfterFlush,
}

/// Union-find over texture ids.
#[derive(Default)]
struct Chains(HashMap<u64, u64>);

impl Chains {
    fn find(&mut self, t: u64) -> u64 {
        let p = *self.0.entry(t).or_insert(t);
        if p == t {
            return t;
        }
        let r = self.find(p);
        self.0.insert(t, r);
        r
    }
    fn union(&mut self, a: u64, b: u64) -> u64 {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            self.0.insert(rb, ra);
        }
        ra
    }
}

/// Links a pass's textures: its targets and loads always; a sampled texture only if it was
/// written earlier in the frame (`written`). Returns the chain root, if the pass touches anything.
fn link(ch: &mut Chains, written: &HashSet<u64>, p: &PassInfo) -> Option<u64> {
    let mut root = None;
    let ts = p.targets.iter().chain(&p.loads).copied()
        .chain(p.samples.iter().copied().filter(|t| written.contains(t)));
    for t in ts {
        root = Some(match root {
            None => ch.find(t),
            Some(r) => ch.union(r, t),
        });
    }
    root
}

/// Buffered form: the whole frame's passes, decided at present.
#[derive(Default)]
pub struct FrameOwner {
    passes: Vec<PassInfo>,
}

impl FrameOwner {
    pub fn push(&mut self, p: PassInfo) {
        self.passes.push(p);
    }
    /// The routes of the frame's passes, in order; clears the frame.
    pub fn present(&mut self) -> Vec<Route> {
        let passes = std::mem::take(&mut self.passes);
        let mut ch = Chains::default();
        let mut written = HashSet::new();
        let roots: Vec<Option<u64>> = passes.iter().map(|p| {
            let r = link(&mut ch, &written, p);
            written.extend(p.targets.iter().copied());
            r
        }).collect();
        let mut bad = HashSet::new();
        for (p, r) in passes.iter().zip(&roots) {
            if !p.accepted {
                bad.insert(r.map(|r| ch.find(r)));
            }
        }
        passes.iter().zip(&roots).map(|(p, r)| {
            let r = r.map(|r| ch.find(r));
            if p.accepted && !bad.contains(&r) { Route::Smelt } else { Route::Vendor }
        }).collect()
    }
}

/// Streaming form with a learned allow-list (see the module docs for its safety argument).
pub struct LearnedOwner {
    n: u32,
    /// Consecutive all-Smelt frames per target.
    streak: HashMap<u64, u32>,
    // This frame:
    ch: Chains,
    written: HashSet<u64>,
    /// Chain roots gone vendor.
    vendor: HashSet<u64>,
    /// Chain roots with a Smelt pass already submitted.
    smelt_ran: HashSet<u64>,
    /// Targets of passes Smelt declined this frame (their chains get no streak credit).
    declined: HashSet<u64>,
    /// Every target seen this frame.
    seen: HashSet<u64>,
}

impl LearnedOwner {
    /// A target needs `n` previous all-Smelt frames (n >= 1) before Smelt takes it.
    pub fn new(n: u32) -> Self {
        LearnedOwner { n: n.max(1), streak: HashMap::new(), ch: Chains::default(), written: HashSet::new(),
            vendor: HashSet::new(), smelt_ran: HashSet::new(), declined: HashSet::new(), seen: HashSet::new() }
    }

    fn allowed(&self, t: u64) -> bool {
        self.streak.get(&t).is_some_and(|&s| s >= self.n)
    }

    /// Routes one pass, now (before it is submitted).
    pub fn route(&mut self, p: &PassInfo) -> Route {
        // A sample of a texture written this frame joins its chain; so does one of a vendor texture.
        let known: Vec<u64> = p.textures().filter(|t| self.written.contains(t) || self.ch.0.contains_key(t)).collect();
        let old_roots: Vec<u64> = known.into_iter().map(|t| self.ch.find(t)).collect();
        let was_vendor = old_roots.iter().any(|r| self.vendor.contains(r));
        let ran = old_roots.iter().any(|r| self.smelt_ran.contains(r));
        let root = link(&mut self.ch, &self.written, p);
        self.written.extend(p.targets.iter().copied());
        self.seen.extend(p.targets.iter().copied());
        let Some(root) = root else {
            return if p.accepted { Route::Smelt } else { Route::Vendor };
        };
        // Re-key per-root sets onto the merged root.
        if was_vendor {
            self.vendor.insert(root);
        }
        if ran {
            self.smelt_ran.insert(root);
        }
        let ok = p.accepted && !self.vendor.contains(&root)
            && p.targets.iter().chain(&p.loads).all(|&t| self.allowed(t));
        if ok {
            self.smelt_ran.insert(root);
            return Route::Smelt;
        }
        self.vendor.insert(root);
        if !p.accepted {
            self.declined.extend(p.targets.iter().chain(&p.loads).copied());
        }
        // One flush per handover: once waited for, the chain's Smelt work is done.
        if self.smelt_ran.remove(&root) { Route::VendorAfterFlush } else { Route::Vendor }
    }

    /// End of frame: every target of an all-accepted chain gains a frame of streak, the others reset.
    pub fn present(&mut self) {
        // A target counts as clean if no pass of its chain was declined this frame (passes only
        // held back by the allow-list still count: that is how a target earns its streak).
        let declined: Vec<u64> = self.declined.drain().collect();
        let bad_roots: HashSet<u64> = declined.into_iter().map(|t| self.ch.find(t)).collect();
        let seen: Vec<u64> = self.seen.drain().collect();
        for t in seen {
            let r = self.ch.find(t);
            let clean = !bad_roots.contains(&r);
            let s = self.streak.entry(t).or_insert(0);
            *s = if clean { s.saturating_add(1) } else { 0 };
        }
        self.ch = Chains::default();
        self.written.clear();
        self.vendor.clear();
        self.smelt_ran.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pass(t: &[u64], l: &[u64], s: &[u64], ok: bool) -> PassInfo {
        PassInfo { targets: t.into(), loads: l.into(), samples: s.into(), accepted: ok }
    }

    #[test]
    fn buffered_independent_targets() {
        let mut f = FrameOwner::default();
        f.push(pass(&[1], &[], &[], true));
        f.push(pass(&[2], &[], &[], false));
        assert_eq!(f.present(), [Route::Smelt, Route::Vendor]);
    }

    #[test]
    fn buffered_decline_spreads_through_load_and_sample() {
        let mut f = FrameOwner::default();
        f.push(pass(&[1], &[], &[], true)); // writes 1
        f.push(pass(&[2], &[], &[1], true)); // samples 1 -> chain {1,2}
        f.push(pass(&[2], &[2], &[], false)); // loads 2, declined
        f.push(pass(&[3], &[], &[9], true)); // samples 9 (not written this frame): own chain
        assert_eq!(f.present(), [Route::Vendor, Route::Vendor, Route::Vendor, Route::Smelt]);
    }

    #[test]
    fn buffered_sample_before_write_does_not_link() {
        let mut f = FrameOwner::default();
        f.push(pass(&[2], &[], &[1], true)); // samples last frame's 1
        f.push(pass(&[1], &[], &[], false));
        assert_eq!(f.present(), [Route::Smelt, Route::Vendor]);
    }

    #[test]
    fn learned_needs_n_clean_frames() {
        let mut o = LearnedOwner::new(2);
        for want in [Route::Vendor, Route::Vendor, Route::Smelt, Route::Smelt] {
            assert_eq!(o.route(&pass(&[1], &[], &[], true)), want);
            o.present();
        }
    }

    #[test]
    fn learned_mid_frame_decline_flushes_and_resets() {
        let mut o = LearnedOwner::new(1);
        o.route(&pass(&[1], &[], &[], true));
        o.present();
        assert_eq!(o.route(&pass(&[1], &[], &[], true)), Route::Smelt);
        assert_eq!(o.route(&pass(&[1], &[1], &[], false)), Route::VendorAfterFlush);
        // The rest of the frame stays vendor for the target, even accepted passes.
        assert_eq!(o.route(&pass(&[1], &[1], &[], true)), Route::Vendor);
        // A pass sampling it joins the vendor chain.
        assert_eq!(o.route(&pass(&[5], &[], &[1], true)), Route::Vendor);
        o.present();
        assert_eq!(o.route(&pass(&[1], &[], &[], true)), Route::Vendor, "streak reset");
    }

    #[test]
    fn learned_never_vendor_then_smelt_on_a_chain() {
        let mut o = LearnedOwner::new(1);
        o.route(&pass(&[1], &[], &[], true));
        o.route(&pass(&[2], &[], &[], true));
        o.present();
        // 2 is written by vendor (declined) first, then 1's Smelt pass samples 2: must not go Smelt.
        assert_eq!(o.route(&pass(&[2], &[], &[], false)), Route::Vendor);
        assert_eq!(o.route(&pass(&[1], &[], &[2], true)), Route::Vendor);
    }
}
