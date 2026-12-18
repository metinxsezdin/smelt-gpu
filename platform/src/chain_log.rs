//! "smelt-chain:" lines (on whenever SMELT_HYBRID is on): per pass, the frame, its chain (target_owner's
//! rule: passes of one frame sharing a target, load or sampled texture; the chain id is its first pass's
//! index in the frame), c0 texture and format, the pipelines' function names, and "accepted" or the first
//! refusal class. To rank single-element replace targets offline. Rate limit: SMELT_HYBRID_CHAIN_MAX lines
//! per frame (default 64) and SMELT_HYBRID_CHAIN_FRAMES frames logged in all (default 300).

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use reims_vgpu_vulkan::offload::PassRecord;

static FRAME: AtomicU64 = AtomicU64::new(0);

struct State {
    frame: u64,
    pass: u64,
    /// texture -> chain id, this frame.
    chain_of: BTreeMap<u64, u64>,
    lines: u64,
    frames_logged: u64,
}

static STATE: Mutex<State> = Mutex::new(State { frame: 0, pass: 0, chain_of: BTreeMap::new(), lines: 0, frames_logged: 0 });

fn env(k: &str, d: u64) -> u64 {
    std::env::var(k).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(d)
}

/// The present observer: a new frame starts after each present.
pub fn present(texture: u64, vk_format: i32, w: u64, h: u64) {
    FRAME.fetch_add(1, Ordering::Relaxed);
    crate::surface_log::present(texture, vk_format, w, h);
}

/// The chain line of one pass and its verdict (`None` = accepted, else the first refusal class).
pub fn pass(rec: &PassRecord, verdict: Option<&str>) {
    let line = {
        let mut s = STATE.lock().unwrap_or_else(|p| p.into_inner());
        let f = FRAME.load(Ordering::Relaxed);
        if f != s.frame {
            if s.lines > 0 {
                s.frames_logged += 1;
            }
            s.frame = f;
            s.pass = 0;
            s.chain_of.clear();
            s.lines = 0;
        }
        let idx = s.pass;
        s.pass += 1;
        let info = crate::target_owner::PassInfo::from_record(rec, false);
        let texs: Vec<u64> = info.targets.iter().chain(&info.loads).chain(&info.samples).copied().collect();
        let chain = texs.iter().filter_map(|t| s.chain_of.get(t)).min().copied().unwrap_or(idx);
        // Merge: every texture of earlier chains this pass touches joins `chain`.
        let old: Vec<u64> = texs.iter().filter_map(|t| s.chain_of.get(t)).copied().collect();
        for v in s.chain_of.values_mut() {
            if old.contains(v) {
                *v = chain;
            }
        }
        for t in &texs {
            s.chain_of.insert(*t, chain);
        }
        if s.lines >= env("SMELT_HYBRID_CHAIN_MAX", 64) || s.frames_logged >= env("SMELT_HYBRID_CHAIN_FRAMES", 300) {
            return;
        }
        s.lines += 1;
        let c0 = rec.colors.iter().find(|c| c.index == 0);
        let (tex, fmt) = c0.map_or((0, u64::MAX), |c| (c.texture, rec.textures.get(&c.texture).map_or(u64::MAX, |t| t.pixel_format)));
        let mut names: Vec<String> = rec.pipelines.values()
            .map(|p| format!("{}+{}", p.vertex.name, p.fragment.as_ref().map_or("-", |f| f.name.as_str()))).collect();
        names.dedup();
        format!("smelt-chain: frame={f} chain={chain} pass={idx} c0={tex}:fmt{fmt} atts={} samples={} pipes=[{}] -> {}",
            rec.colors.len(), info.samples.len(), names.join(" "), verdict.unwrap_or("accepted"))
    };
    eprintln!("{line}");
}
