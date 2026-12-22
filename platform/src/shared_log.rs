//! What Smelt could import of iOS's own textures (`SMELT_SHARED_IMAGES=1`, iDroid's side makes them in rows an Android
//! hardware buffer holds): counted from the passes the hook offers, a sample of all (one that comes while the executor is
//! busy is skipped). Nothing is imported or drawn. Lines start with `smelt-shared: passes`.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use reims_vgpu_vulkan::offload::{PassRecord, RecCmd, SharedPicture};

/// Sizes told of, and textures remembered.
const MAX_KINDS: usize = 32;
const MAX_SEEN: usize = 4096;
/// Passes between two lines.
const EVERY: u64 = 500;

/// (`MTLPixelFormat` of the use, width, height, bytes a row).
type Kind = (u64, u32, u32, u64);

#[derive(Default)]
struct Log {
    passes: u64,
    /// Whose colour 0 is shared; of those, whose every sampled texture is too.
    target: u64,
    whole: u64,
    /// With a texture bound by a call the record does not tell: in neither of the two sums.
    unknown: u64,
    /// The numbers of the memories seen, and their bytes.
    seen: BTreeSet<u64>,
    bytes: u64,
    /// As colour 0 and as a source: passes by kind.
    targets: BTreeMap<Kind, u64>,
    sources: BTreeMap<Kind, u64>,
    /// Sources and targets that are not shared, by format and size.
    ordinary: BTreeMap<(&'static str, u64, u64, u64), u64>,
    /// Why Smelt has no words for a shared source.
    no_words: BTreeMap<String, u64>,
}
static LOG: Mutex<Option<Log>> = Mutex::new(None);

/// Whether a command of selector `sel` may bind textures the record does not name.
fn binds_textures(sel: &str) -> bool {
    ["Texture", "useResource", "useHeap", "executeCommands"].iter().any(|s| sel.contains(s))
}

/// Why Smelt refuses to sample `p` as `format`, if it does: what no capture shows is never tried.
fn no_words(p: &SharedPicture, format: u64) -> Option<String> {
    let bpp = match format {
        70 | 80 => 4,
        115 => 8,
        f => return Some(format!("a linear source of MTLPixelFormat {f} was never captured")),
    };
    // Rows of any length are captured for these three (capshare1).
    (p.bytes_per_row % bpp != 0 || p.bytes_per_row < bpp * p.width as u64).then(|| format!("rows of {} bytes for {} texels", p.bytes_per_row, p.width))
}

fn count<K: Ord>(m: &mut BTreeMap<K, u64>, k: K) {
    if m.len() < MAX_KINDS || m.contains_key(&k) {
        *m.entry(k).or_default() += 1;
    }
}

impl Log {
    fn pass(&mut self, rec: &PassRecord) {
        self.passes += 1;
        let c0 = rec.colors.iter().find(|c| c.index == 0).map(|c| c.texture);
        let mut sampled = BTreeSet::new();
        let mut unknown = false;
        for c in &rec.cmds {
            match c {
                RecCmd::FragmentTexture { texture: Some(id), .. } => { sampled.insert(*id); }
                RecCmd::Other(sel) => unknown |= binds_textures(sel),
                _ => {}
            }
        }
        let mut of = |id: u64, target: bool| {
            let Some(t) = rec.textures.get(&id) else { return false };
            let Some(p) = &t.shared else {
                count(&mut self.ordinary, (if target { "target" } else { "source" }, t.pixel_format, t.width, t.height));
                return false;
            };
            if self.seen.len() < MAX_SEEN && self.seen.insert(p.id) {
                self.bytes += p.size;
            }
            count(if target { &mut self.targets } else { &mut self.sources }, (t.pixel_format, p.width, p.height, p.bytes_per_row));
            if !target && let Some(why) = no_words(p, t.pixel_format) {
                count(&mut self.no_words, why);
            }
            true
        };
        let target = c0.is_some_and(|id| of(id, true));
        let sources = sampled.into_iter().fold(true, |all, id| of(id, false) && all);
        self.unknown += unknown as u64;
        self.target += target as u64;
        self.whole += (target && sources && !unknown) as u64;
    }

    fn lines(&self) -> Vec<String> {
        let share = |n: u64| 100 * n / self.passes.max(1);
        let most = |m: &BTreeMap<Kind, u64>| {
            let mut v: Vec<_> = m.iter().collect();
            v.sort_by_key(|k| std::cmp::Reverse(k.1));
            v.iter().take(8).map(|((f, w, h, row), n)| format!("fmt{f} {w}x{h} row {row} x{n}")).collect::<Vec<_>>().join(", ")
        };
        let mut rest: Vec<_> = self.ordinary.iter().collect();
        rest.sort_by_key(|k| std::cmp::Reverse(k.1));
        let rest: Vec<_> = rest.iter().take(8).map(|((what, f, w, h), n)| format!("{what} fmt{f} {w}x{h} x{n}")).collect();
        vec![
            format!("smelt-shared: passes {}: colour 0 shared {} ({}%), and every sampled texture {} ({}%), textures by an unrecorded call {}; would import {} buffers, {} MiB",
                self.passes, self.target, share(self.target), self.whole, share(self.whole), self.unknown, self.seen.len(), self.bytes >> 20),
            format!("smelt-shared: passes: targets [{}] sources [{}]", most(&self.targets), most(&self.sources)),
            format!("smelt-shared: passes: not shared [{}] no words for {:?}", rest.join(", "), self.no_words),
        ]
    }
}

/// `SMELT_SHARED_IMAGES=1`, as iDroid's side reads it.
fn wanted() -> bool {
    static W: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *W.get_or_init(|| std::env::var("SMELT_SHARED_IMAGES").is_ok_and(|v| v.trim() == "1"))
}

/// A pass the hook offered.
pub fn pass(rec: &PassRecord) {
    if !wanted() {
        return;
    }
    let lines = {
        let Ok(mut l) = LOG.lock() else { return };
        let l = l.get_or_insert_with(Log::default);
        l.pass(rec);
        if l.passes % EVERY == 0 { l.lines() } else { Vec::new() }
    };
    lines.iter().for_each(|l| eprintln!("{l}"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use reims_vgpu_vulkan::offload::{RecAttachment, RecTexture};

    fn texture(shared: Option<(u64, u64)>, format: u64) -> RecTexture {
        let mut t = RecTexture::default();
        (t.pixel_format, t.width, t.height) = (format, 780, 1740);
        t.shared = shared.map(|(id, bytes_per_row)| SharedPicture { id, fd: 5, offset: 0, bytes_per_row, size: 3 << 20, format: 44, width: 780, height: 1740 });
        t
    }
    fn pass(target: RecTexture, sources: Vec<RecTexture>, other: Option<&'static str>) -> PassRecord {
        let mut rec = PassRecord::default();
        rec.colors.push(RecAttachment { index: 0, texture: 1, load: 2, store: 1, clear: [0; 4] });
        rec.textures.insert(1, target);
        for (i, t) in sources.into_iter().enumerate() {
            rec.textures.insert(10 + i as u64, t);
            // Bound twice: one texture.
            rec.cmds.extend([0, 1].map(|index| RecCmd::FragmentTexture { texture: Some(10 + i as u64), index }));
        }
        rec.cmds.push(RecCmd::FragmentTexture { texture: None, index: 2 });
        rec.cmds.extend(other.map(RecCmd::Other));
        rec
    }

    #[test]
    fn a_pass_counts_as_whole_only_with_every_texture_known_and_shared() {
        let mut l = Log::default();
        let (a, b, plain) = (texture(Some((1, 3200)), 80), texture(Some((2, 3120)), 70), texture(None, 80));
        l.pass(&pass(a.clone(), vec![b.clone()], None));
        l.pass(&pass(a.clone(), vec![], Some("setBlendColor")));
        l.pass(&pass(a.clone(), vec![b.clone(), plain.clone()], None));
        l.pass(&pass(a.clone(), vec![b.clone()], Some("setFragmentTextures:withRange:")));
        l.pass(&pass(plain, vec![a.clone()], None));
        l.pass(&PassRecord::default());
        assert_eq!((l.passes, l.target, l.whole, l.unknown), (6, 4, 2, 1));
        assert_eq!((l.seen.len(), l.bytes), (2, 6 << 20));
        assert_eq!(l.sources[&(70, 780, 1740, 3120)], 3);
        // Longer rows have words, for RGBA16F too; rows too short and a format never captured in rows are named.
        assert!(l.no_words.is_empty());
        let of = |row, format| no_words(&texture(Some((3, row)), format).shared.unwrap(), format);
        assert_eq!((of(3200, 80), of(6272, 115)), (None, None));
        assert!(of(3116, 80).unwrap().contains("rows of 3116") && of(3200, 55).unwrap().contains("MTLPixelFormat 55"));
        let lines = l.lines();
        assert!(lines[0].contains("passes 6: colour 0 shared 4 (66%), and every sampled texture 2 (33%)"), "{}", lines[0]);
        assert!(lines[0].ends_with("would import 2 buffers, 6 MiB") && lines[2].contains("source fmt80 780x1740 x1"), "{lines:?}");
    }
}
