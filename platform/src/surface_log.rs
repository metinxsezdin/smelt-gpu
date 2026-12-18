//! Measurement for replace mode's surface locator (2026-12-18): `smelt-surface:` lines on stderr, once per
//! distinct swapchain image at its first present (at most [`MAX_IMAGES`]). Logged only: the record texture id, the
//! image's VkFormat (raw) and extent, the vendor's 6.16 maps / 6.8 allocations at least the image's RGBA8 size (as
//! the vendorgrab IoctlLog saw them; candidates by size, never linked), and colour attachment 0's texture id and
//! pixel format of the passes that targeted it. Installed only when `SMELT_HYBRID` is on (hybrid::install).
use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;

use reims_vgpu_vulkan::offload::PassRecord;

/// Distinct images logged before the log goes quiet.
pub const MAX_IMAGES: usize = 16;
/// Candidates per kind per fd.
const MAX_CANDS: usize = 4;

#[derive(Default)]
struct Log {
    /// c0 texture -> (pixel format -> passes).
    c0: BTreeMap<u64, BTreeMap<u64, u64>>,
    logged: HashSet<u64>,
}
static LOG: Mutex<Option<Log>> = Mutex::new(None);

/// A pass the hook offered: counts its colour attachment 0 (texture, pixel format).
pub fn pass(rec: &PassRecord) {
    let Some(c) = rec.colors.iter().find(|c| c.index == 0) else { return };
    let fmt = rec.textures.get(&c.texture).map_or(u64::MAX, |t| t.pixel_format);
    let Ok(mut l) = LOG.lock() else { return };
    let l = l.get_or_insert_with(Log::default);
    if !l.c0.contains_key(&c.texture) && l.c0.len() >= 256 {
        return; // bounded
    }
    *l.c0.entry(c.texture).or_default().entry(fmt).or_insert(0) += 1;
}

/// The line for one image (pure; tests).
pub fn line(texture: u64, vk_format: i32, w: u64, h: u64, passes: Option<&BTreeMap<u64, u64>>) -> String {
    let p = match passes {
        Some(m) => m.iter().map(|(f, n)| format!("fmt{f}x{n}")).collect::<Vec<_>>().join(","),
        None => "none".into(),
    };
    format!("smelt-surface: image tex={texture} vkformat={vk_format} extent={w}x{h} rgba8_bytes={} c0_passes[tex={texture}]={p}", w * h * 4)
}

/// At each swapchain present (reims-vgpu `offload::present_seen`): logs a new image once.
pub fn present(texture: u64, vk_format: i32, w: u64, h: u64) {
    let _ = std::panic::catch_unwind(|| {
        let first = {
            let Ok(mut l) = LOG.lock() else { return };
            let l = l.get_or_insert_with(Log::default);
            if l.logged.len() >= MAX_IMAGES || !l.logged.insert(texture) {
                return;
            }
            let others: Vec<String> = l.c0.iter().filter(|(t, _)| **t != texture).take(8)
                .map(|(t, m)| format!("{t}:{}", m.iter().map(|(f, n)| format!("fmt{f}x{n}")).collect::<Vec<_>>().join("/"))).collect();
            (line(texture, vk_format, w, h, l.c0.get(&texture)), others)
        };
        eprintln!("{}", first.0);
        eprintln!("smelt-surface:   other c0 textures seen (tex:fmt x passes): {}", if first.1.is_empty() { "none".into() } else { first.1.join(" ") });
        let min = w.saturating_mul(h).saturating_mul(4);
        let maps = crate::vgrab_phone::mappings_at_least(min, MAX_CANDS);
        if maps.is_empty() {
            eprintln!("smelt-surface:   vendor ioctl log: none (interposer not installed or no bridge calls seen)");
        }
        for (fd, m, a) in maps {
            let m: Vec<String> = m.iter().map(|(va, fl, len, pmr)| format!("va={va:#x} len={len:#x} pmr={pmr:#x} fl={fl:#x}")).collect();
            let a: Vec<String> = a.iter().map(|(pmr, fl, len)| format!("pmr={pmr:#x} len={len:#x} fl={fl:#x}")).collect();
            eprintln!("smelt-surface:   fd={fd} 6.16 maps>=img (newest first, by size only, unlinked): [{}] 6.8 allocs: [{}]", m.join("; "), a.join("; "));
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_line_names_texture_format_extent_and_passes() {
        let mut m = std::collections::BTreeMap::new();
        m.insert(80, 3);
        let l = super::line(7, 44, 780, 1740, Some(&m));
        assert_eq!(l, "smelt-surface: image tex=7 vkformat=44 extent=780x1740 rgba8_bytes=5428800 c0_passes[tex=7]=fmt80x3");
    }
}
