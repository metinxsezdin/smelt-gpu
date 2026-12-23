//! iOS's UI passes with iOS's own pictures in place (`SMELT_UI_SHARED`, off by default; design and what is proven: SHARED-TARGETS.md).
//!
//! With `SMELT_SHARED_IMAGES=1` iDroid makes textures in Android hardware buffers whose texels lie in rows, and a recorded pass names
//! their memory (`RecTexture::shared`). Here such a texture is mapped at a GPU address of the job instead of copied into it, and the
//! target gets the size, row length and words of iOS's own image.
//!
//! - `SMELT_UI_SHARED=1`: [`beside`]. After a pass came out equal by copies (`uilive`), the same pass again with its sources in place, into
//!   memory of Smelt's own that has the shape of iOS's target. Nothing of iOS's is written.
//! - [`into`] draws into iOS's own image. It needs a [`Turn`]: Vulkan done with the pictures before our job, and held until after it.
//!   iDroid's comes through `turn`; a call without one is refused ("shared-fence").
//!
//! An import lives as long as its job: `PvrExecutor::run_replay_to` maps each picture whole, waits for the job and unmaps it. A refused
//! import, a hang or a late fence ends the executor for the process.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use reims_vgpu_vulkan::offload::{LateDmaBuf, PassRecord, RecTexture};
use smelt_cmd::snap::Snapshot;
use smelt_cmd::{build, passes, Desc, Format, Target, Tiling};
use smelt_kmd::import::{VaAllocator, GUEST_WINDOW};

use crate::hybrid::{Kicked, Step};
use crate::iosgpu::{IosBase, ReplayKicker, RELOCATED_TARGET_VA};
use crate::pvrexec::HostRegion;
use crate::sync::FenceWait;
use crate::turn::lap;
use crate::uimips;
use crate::uisession::Texels;
use crate::uilive::{difference, Difference, No, Plan};
use crate::uipass::{self, Checked, Outside, Pipes, Reload, Span, Ui, BGRA8};

fn no<T>(class: &str, detail: impl Into<String>) -> Result<T, No> {
    Err(No(class.into(), detail.into()))
}

/// Sizes of a linear BGRA8 colour 0 with iOS's two memoryless attachments that captures show, CLEAR and LOAD (cap21, capshare1, capshare2;
/// 1080x2410 too, which is larger than a pass may be here). Its row length is a field of its own: 128, 320 and 800 pixels for widths of 100,
/// 300 and 780 change 3D +0x10c and the image states' stride alone.
pub const TARGET_SIZES: [(u32, u32); 5] = [(32, 32), (64, 64), (100, 36), (300, 300), (780, 1740)];
/// The most bytes of a target in memory of our own: 780x1740 in rows of up to 832 pixels.
const ROOM: u64 = (832 * 4 * 1740_u64).next_multiple_of(0x1000);
/// The longest wait for Vulkan's turn to end.
const TURN_WAIT: Duration = Duration::from_millis(100);

/// `SMELT_UI_SHARED=1`.
pub fn wanted() -> bool {
    static W: OnceLock<bool> = OnceLock::new();
    *W.get_or_init(|| std::env::var("SMELT_UI_SHARED").is_ok_and(|v| v == "1"))
}

/// The bytes the executor's own target needs for [`beside`]; none while it is off.
pub fn room() -> usize {
    if wanted() { ROOM as usize } else { 0 }
}

/// A texture's memory as iDroid tells of it, checked: a whole picture in rows that Smelt has the words for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    /// The memory's number: two textures of one number are one memory. Numbers of [`COPIES`] on are iDroid's buffers of kept copies.
    pub id: u64,
    pub fd: i32,
    /// The whole memory's bytes: it is mapped whole or not at all (importq1).
    pub size: u64,
    /// Texels from a row to the next.
    pub row: u32,
    pub width: u32,
    pub height: u32,
    /// `MTLPixelFormat`.
    pub format: u64,
    /// The first row's first byte in the memory: a page's first. 0 for iOS's own pictures.
    pub offset: u64,
}

/// iDroid numbers its images and its exported buffers apart; here the buffers' numbers begin at this.
const COPIES: u64 = 1 << 63;
/// Texels of ours made of a kept copy: its number and this.
const PLACED: u64 = 1 << 62;
/// The most of them this thread keeps, in bytes.
const PLACED_MOST: usize = 24 << 20;

/// Texels by their number, each with when it was last used, and the uses so far.
type Kept = (BTreeMap<u64, (Arc<Vec<u8>>, u64)>, u64);
thread_local!(static KEPT: std::cell::RefCell<Kept> = const { std::cell::RefCell::new((BTreeMap::new(), 0)) });

/// The levels of `t` as the vendor's texture unit reads them, if a session is there to hold them and iDroid has kept the copy since an earlier pass:
/// what changes with every pass, as the blur chains do, is placed in its job alone (`uipass`). A copy is placed once, whatever slots it goes to.
fn placed_copy(t: &RecTexture, levels: u32) -> Option<(u64, Arc<Vec<u8>>)> {
    let b = t.late.as_ref().filter(|_| levels > 1 && crate::uisession::on())?.wait(Duration::ZERO).ok()?;
    // Told by iDroid with the changes the feature `turn` stands for.
    #[cfg(feature = "turn")]
    let kept = b.kept;
    #[cfg(not(feature = "turn"))]
    let kept = { drop(b); None };
    placed(kept?, || {
        let (w, h) = (u32::try_from(t.width).ok()?, u32::try_from(t.height).ok()?);
        uimips::refusal(u32::try_from(t.pixel_format).ok()?, w, h, levels).is_none().then_some(())?;
        let rows = crate::uilive::wait_levels(t.late.as_ref()?, (w, h, levels, 4), std::time::Instant::now()).ok()?;
        uimips::place(&rows, w, h, levels).ok()
    })
}

/// Whether a job takes the levels of `t` from what a session keeps ([`pictures`]).
pub(crate) fn is_placed(t: &RecTexture, levels: u32) -> bool {
    placed_copy(t, levels).is_some()
}

fn placed(number: u64, make: impl FnOnce() -> Option<Vec<u8>>) -> Option<(u64, Arc<Vec<u8>>)> {
    KEPT.with_borrow_mut(|(kept, now)| {
        *now += 1;
        let bytes = match kept.get_mut(&number) {
            Some(k) => { k.1 = *now; k.0.clone() }
            None => {
                let new = Arc::new(make()?);
                kept.insert(number, (new.clone(), *now));
                while kept.len() > 1 && kept.values().map(|k| k.0.len()).sum::<usize>() > PLACED_MOST {
                    let old = *kept.iter().min_by_key(|k| k.1.1)?.0;
                    kept.remove(&old);
                }
                new
            }
        };
        Some((PLACED | number, bytes))
    })
}

impl Picture {
    /// The copy of `t` that a turn brought, if it lies in memory our job can map and is of one level: rows without gaps, as the job would have
    /// placed them itself, so its entry is the one of every pass drawn by copies (`uipass`). Its texels never change while the record lives.
    pub fn of_copy(t: &RecTexture, levels: u32) -> Option<Picture> {
        let b = t.late.as_ref()?.wait(Duration::ZERO).ok()?;
        let d = b.dmabuf?;
        let bpp = uipass::texel_bytes(u32::try_from(t.pixel_format).ok()?)? as u64;
        let (width, height) = (u32::try_from(t.width).ok()?, u32::try_from(t.height).ok()?);
        let need = (t.width * bpp * t.height).next_multiple_of(0x1000);
        let fits = levels == 1 && width > 0 && height > 0 && b.bytes_per_row as u64 == t.width * bpp && d.fd >= 0;
        (fits && d.offset % 0x1000 == 0 && d.size % 0x1000 == 0 && d.offset + need <= d.size)
            .then_some(Picture { id: COPIES | d.id, fd: d.fd, size: d.size, row: width, width, height, format: t.pixel_format, offset: d.offset })
    }

    /// Whether it is one.
    pub fn is_copy(&self) -> bool {
        self.id >= COPIES
    }

    /// The picture under `t`; None: its memory is Vulkan's alone.
    pub fn of(t: &RecTexture) -> Result<Option<Picture>, No> {
        let Some(s) = t.shared else { return Ok(None) };
        // (bytes a texel, `VkFormat`). A source in longer rows is confirmed for these three (capshare1); BGRA8 sRGB has one capture.
        let (bpp, vk) = match t.pixel_format {
            80 => (4, 44),
            70 => (4, 37),
            115 => (8, 97),
            f => return no("shared-format", format!("MTLPixelFormat {f} in shared memory")),
        };
        if s.format != vk {
            return no("shared-format", format!("MTLPixelFormat {} over an image of VkFormat {}", t.pixel_format, s.format));
        }
        if (t.width, t.height) != (s.width as u64, s.height as u64) || t.width == 0 || t.height == 0 || t.mipmap_level_count > 1 {
            return no("shared-size", format!("a {}x{} texture over a {}x{} image", t.width, t.height, s.width, s.height));
        }
        if s.offset != 0 {
            return no("shared-offset", format!("a picture {:#x} bytes into its memory", s.offset));
        }
        let row = s.bytes_per_row / bpp;
        if s.bytes_per_row % bpp != 0 || row < s.width as u64 || row > 8192 {
            return no("shared-pitch", format!("rows of {} bytes for {} texels of {bpp}", s.bytes_per_row, s.width));
        }
        let need = s.bytes_per_row * s.height as u64;
        if s.size < need || s.size % 0x1000 != 0 {
            return no("shared-length", format!("{:#x} bytes for {} rows of {}", s.size, s.height, s.bytes_per_row));
        }
        if s.fd < 0 {
            return no("shared-fd", format!("descriptor {}", s.fd));
        }
        Ok(Some(Picture { id: s.id, fd: s.fd, size: s.size, row: row as u32, width: s.width, height: s.height, format: t.pixel_format, offset: 0 }))
    }

    /// As a colour 0: what the job is made for.
    fn target(&self) -> Result<Desc, No> {
        if self.format != BGRA8 {
            return no("shared-target-format", format!("MTLPixelFormat {}", self.format));
        }
        if !TARGET_SIZES.contains(&(self.width, self.height)) {
            return no("shared-target-size", format!("{}x{}: no capture with iOS's attachments", self.width, self.height));
        }
        if self.size > ROOM {
            return no("shared-length", format!("a target of {:#x} bytes", self.size));
        }
        let mut d = Desc::with_rows(Target { width: self.width, height: self.height, tiling: Tiling::Linear, format: Format::Bgra8 }, self.row);
        (d.layout.image, d.layout.image_size) = (RELOCATED_TARGET_VA, self.size);
        passes::pass_ok(&d, &passes::ios_attachments(0)).map_err(|e| No("shared-target-size".into(), e.to_string()))?;
        nameable(d.layout.image)?;
        Ok(d)
    }

    fn region(&self, keep: &Arc<PassRecord>) -> Arc<HostRegion> {
        let d = LateDmaBuf { id: self.id, fd: self.fd, offset: 0, size: self.size };
        Arc::new(HostRegion::of_dmabuf(d, self.size as usize, Arc::clone(keep)))
    }
}

/// The end-of-tile program holds bits 12 to 25 of the target's address and nothing says where others go (`size::usc_addr_words` drops them).
fn nameable(image: u64) -> Result<(), No> {
    if image & !0x3ff_f000 == 0x80_0000_0000 { Ok(()) } else { no("shared-target-address", format!("{image:#x}")) }
}

/// The pictures of a pass.
#[derive(Clone, Debug)]
pub struct Pictures {
    /// Colour 0, or why it is no target for us.
    pub target: Result<Picture, No>,
    /// By index into `Plan::textures`; the others are copied.
    pub textures: BTreeMap<usize, Picture>,
    /// Those with levels that a session keeps placed ([`placed`]): their number and bytes.
    pub placed: BTreeMap<usize, (u64, Arc<Vec<u8>>)>,
}

/// What of `rec` lies in shared memory. A shared texture that does not fit what we know refuses the pass.
pub fn pictures(rec: &PassRecord, plan: &Plan) -> Result<Pictures, No> {
    let t0 = rec.colors.iter().find(|c| c.index == 0).and_then(|c| rec.textures.get(&c.texture));
    let Some(t0) = t0 else { return no("shared-none", "no colour 0") };
    let (mut textures, mut placed) = (BTreeMap::new(), BTreeMap::new());
    for (i, (id, ..)) in plan.textures.iter().enumerate() {
        let Some(t) = rec.textures.get(id) else { return no("ui-texture", "not recorded") };
        let p = match Picture::of(t)? {
            Some(p) => p,
            None => match Picture::of_copy(t, plan.levels[i]) {
                Some(p) => { textures.insert(i, p); continue }
                None => {
                    placed.extend(placed_copy(t, plan.levels[i]).map(|x| (i, x)));
                    continue;
                }
            },
        };
        // Two textures may be one memory: a view of the target, for one.
        if t0.shared.is_some_and(|s| s.id == p.id) {
            return no("shared-loop", format!("the pass samples its own target's memory ({})", p.id));
        }
        textures.insert(i, p);
    }
    let target = Picture::of(t0).and_then(|p| p.map_or_else(|| no("shared-none", "colour 0 is Vulkan's alone"), Ok)).and_then(|p| p.target().map(|_| p));
    Ok(Pictures { target, textures, placed })
}

/// The parts of `uilive`'s worker a job is made from.
pub struct Maker<'a> {
    pub kicker: &'a ReplayKicker,
    pub base: &'a IosBase,
    pub pipes: &'a Pipes,
    pub reload: Option<&'a Reload>,
}

/// A checked job, ready to submit.
pub struct Prepared {
    kicker: ReplayKicker,
    pub desc: Desc,
    pub snap: Snapshot,
    /// The TA command, where it is not `build::ta(desc)`.
    pub ta: Vec<u32>,
    pub textures: Vec<(u64, Arc<HostRegion>)>,
    /// Those of ours that a session keeps.
    pub texels: Vec<Texels>,
    pub checked: Checked,
}

/// The vendor's render size with several attachments: rounded up to 8, in the TA command and in the 3D command's size words (all linear
/// captures with 2 and 3 attachments). The target's own size stays exact.
pub(crate) fn round_to_8(desc: &Desc, snap: &mut Snapshot) -> Result<Vec<u32>, No> {
    let mut up = desc.clone();
    (up.target.width, up.target.height) = (desc.target.width.next_multiple_of(8), desc.target.height.next_multiple_of(8));
    let (d3, words) = (snap.parts.get_mut("3D").filter(|w| w.len() * 4 == build::D3_BYTES), build::d3(&up).words);
    let d3 = d3.ok_or_else(|| No("shared-base".into(), "no 3D command".into()))?;
    for off in [0x68, 0x6c, 0x74, 0x78, 0x7c, 0x80, 0x84, 0x88] {
        d3[off / 4] = words[off / 4];
    }
    let mut ta = build::ta(desc, 0).words;
    ta[0x84 / 4] = build::ta(&up, 0).words[0x84 / 4];
    Ok(ta)
}

/// Where pictures lie in the jobs' address spaces: a memory at the same address in every job, so that a session finds it there again
/// (`uisession::Beside`).
struct Places {
    free: VaAllocator,
    /// By the memory's number: address, bytes, and the job that last had it.
    of: BTreeMap<u64, (u64, u64, u64)>,
    job: u64,
}

thread_local!(static PLACES: std::cell::RefCell<Option<Places>> = const { std::cell::RefCell::new(None) });

/// The thread's [`Places`], for one job.
struct Taken(Places);

impl Places {
    fn take() -> Taken {
        let mut p = PLACES.take().unwrap_or_else(|| Places { free: VaAllocator::new(GUEST_WINDOW.0, GUEST_WINDOW.1), of: BTreeMap::new(), job: 0 });
        p.job += 1;
        Taken(p)
    }
}

impl Taken {
    /// Where memory `id` of `size` bytes lies. Those named longest ago make room, never one of this job. None: there is none.
    fn of(&mut self, id: u64, size: u64) -> Option<u64> {
        let p = &mut self.0;
        if let Some(at) = p.of.get_mut(&id).filter(|at| at.1 == size) {
            at.2 = p.job;
            return Some(at.0);
        }
        // A number stands for one memory, whose size does not change; if it did, the old place is not this one's.
        if let Some(old) = p.of.remove(&id) {
            p.free.free(old.0);
        }
        loop {
            if let Some(va) = p.free.alloc(size, 0x1_0000) {
                p.of.insert(id, (va, size, p.job));
                return Some(va);
            }
            let (old, at) = p.of.iter().filter(|(_, at)| at.2 != p.job).min_by_key(|(_, at)| at.2).map(|(id, at)| (*id, at.0))?;
            p.of.remove(&old);
            p.free.free(at);
        }
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        let empty = Places { free: VaAllocator::new(0, 0), of: BTreeMap::new(), job: 0 };
        PLACES.set(Some(std::mem::replace(&mut self.0, empty)));
    }
}

/// Where the partial-render program would store its tiles, whole (`passes::pr_program`: 4 tile words). Nothing is allocated there.
fn spill(w: u32, h: u32) -> (u64, u64) {
    let (wp, hp) = (w.next_power_of_two() as u64, h.next_power_of_two() as u64);
    (uipass::spill_va(), wp * hp * 16)
}

/// Where the pictures of a pass lie in its job: the kicker of its target, what of the job is outside it, and the memories to map.
pub(crate) struct Laid {
    pub kicker: ReplayKicker,
    pub outside: Outside,
    pub textures: Vec<(u64, Arc<HostRegion>)>,
    pub texels: Vec<Texels>,
}

pub(crate) fn lay(m: &Maker, ui: &Ui, pics: &Pictures, keep: &Arc<PassRecord>) -> Result<Laid, No> {
    let desc = match &pics.target {
        Ok(p) if (p.width, p.height) != (ui.width, ui.height) => return no("shared-size", format!("a {}x{} pass into a {}x{} picture", ui.width, ui.height, p.width, p.height)),
        Ok(p) => Some(p.target()?),
        Err(_) => None,
    };
    let mut outside = Outside { own_size: desc.is_some(), textures: BTreeMap::new(), tight: false };
    let mut places = Places::take();
    let mut mapped: BTreeMap<u64, (u64, Picture)> = BTreeMap::new();
    for (&i, p) in &pics.textures {
        let t = ui.textures.get(i).ok_or_else(|| No("ui-texture".into(), "no such texture".into()))?;
        if (t.format as u64, t.width, t.height) != (p.format, p.width, p.height) {
            return no("shared-size", format!("texture {i} is {}x{} of format {}, its picture {}x{} of {}", t.width, t.height, t.format, p.width, p.height, p.format));
        }
        let va = match mapped.get(&p.id) {
            Some((va, q)) if (q.fd, q.size) == (p.fd, p.size) => *va,
            Some(_) => return no("shared-memory", format!("memory {} is told of in two ways", p.id)),
            None => {
                let va = places.of(p.id, p.size).ok_or_else(|| No("shared-address".into(), format!("no {:#x} bytes free for picture {}", p.size, p.id)))?;
                mapped.insert(p.id, (va, *p));
                va
            }
        };
        // Of a buffer of copies its own pages alone.
        let size = if p.is_copy() { (p.row as u64 * t.texel_bytes() * p.height as u64).next_multiple_of(0x1000) } else { p.size };
        outside.textures.insert(i, Span { va: va + p.offset, size, row: p.row, placed: false });
    }
    let mut texels = Vec::new();
    for (i, x) in &pics.placed {
        let va = places.of(x.0, (x.1.len() as u64).next_multiple_of(0x1000)).ok_or_else(|| No("shared-address".into(), format!("no {:#x} bytes free for texels", x.1.len())))?;
        outside.textures.insert(*i, Span { va, size: (x.1.len() as u64).next_multiple_of(0x1000), row: 0, placed: true });
        texels.push(Texels { va, id: x.0, bytes: x.1.clone() });
    }
    let kicker = m.kicker.beside(desc.unwrap_or_else(|| m.kicker.desc.clone()));
    let size = (kicker.desc.target.width, kicker.desc.target.height);
    let s = spill(size.0, size.1);
    let target = (kicker.desc.layout.image, kicker.desc.layout.image_size);
    if let Some(o) = mapped.values().map(|(va, p)| (*va, p.size)).chain([target]).find(|o| o.0 < s.0 + s.1 && s.0 < o.0 + o.1) {
        return no("shared-address", format!("{:#x}+{:#x} lies where a partial render would store {:#x}+{:#x}", o.0, o.1, s.0, s.1));
    }
    Ok(Laid { kicker, outside, textures: mapped.values().map(|(va, p)| (*va, p.region(keep))).collect(), texels })
}

/// The job of `ui` with `pics` in place, checked. `keep` is held as long as the kernel may use the pictures.
pub fn prepare(m: &Maker, ui: &Ui, pics: &Pictures, keep: &Arc<PassRecord>) -> Result<Prepared, No> {
    let refused = |e: &str| crate::uilive::no_of(e);
    let Laid { kicker, outside, textures, texels } = lay(m, ui, pics, keep)?;
    // What still goes through the job: the texels of what is not mapped.
    let copied = ui.textures.iter().enumerate().filter(|(i, _)| !outside.textures.contains_key(i)).map(|(_, t)| t.bytes.len() as u64).sum();
    crate::uisession::say("texel-bytes", copied);
    lap("prepare");
    if crate::uisession::slim() {
        let m = crate::uisession::make_beside(m.base, &kicker, m.pipes, ui, m.reload, &outside).map_err(|e| refused(&e))?;
        lap("build");
        return Ok(Prepared { kicker, desc: m.desc, snap: m.job.snap, ta: m.ta, textures, texels, checked: m.checked });
    }
    let job = uipass::build_beside(m.base, m.pipes, ui, m.reload, &outside).map_err(|e| refused(&e))?;
    lap("build");
    let size = (kicker.desc.target.width, kicker.desc.target.height);
    let (desc, mut snap) = kicker.finish_as(size, &job.snap, ui.load).map_err(|e| match e { Step::Refuse(e) | Step::Fault(e) => refused(&e) })?;
    lap("finish");
    let ta = if outside.own_size { round_to_8(&desc, &mut snap)? } else { vec![] };
    let checked = uipass::check_beside(m.base, &snap, &job, ui, m.pipes, &desc, &crate::pvrexec::reserved(&desc), &outside).map_err(|e| refused(&e))?;
    lap("check");
    Ok(Prepared { kicker, desc, snap, ta, textures, texels, checked })
}

impl Prepared {
    /// Submits it and waits for its fence. An error is the end of Smelt in this process, and `keep` then stays for good: the kernel or the
    /// GPU may still have the pictures.
    fn submit(&mut self, into: Option<i32>, before: Option<(&[u8], usize)>, keep: &Arc<PassRecord>) -> Result<(), String> {
        let ended = match self.kicker.kick_beside(&self.desc, &self.snap, std::mem::take(&mut self.ta), &self.textures, &self.texels, into, before) {
            Ok(Kicked { fence, .. }) => match fence.wait(Duration::ZERO) {
                FenceWait::Signalled => return Ok(()),
                f => format!("the GPU's fence {f:?}"),
            },
            Err(Step::Refuse(e) | Step::Fault(e)) => e,
        };
        self.kicker.exec.poison_keep();
        std::mem::forget(Arc::clone(keep));
        Err(ended)
    }
}

/// How a pass on shared pictures ended.
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    /// Nothing was submitted.
    NotDrawn(No),
    /// [`beside`]: compared with Vulkan's picture.
    Compared(Difference, Sources),
    /// [`into`]: iOS's image holds our picture.
    Drawn,
    /// Submitted, or its import refused: nothing more is submitted in this process.
    Over(String),
}

/// Whether iOS's textures held, right after our job, what the pass had sampled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sources {
    Same,
    /// Other bytes: written since, or Vulkan's writes are not visible to the CPU. A different picture says nothing.
    Moved,
    /// The CPU cannot read them.
    Unknown,
}

/// A dma-buf's bytes as the CPU sees them now ([`look`]).
pub type Look<'a> = dyn Fn(i32, u64) -> Option<Vec<u8>> + 'a;

fn sources(look: &Look<'_>, pics: &Pictures, ui: &Ui) -> Sources {
    let mut all = Sources::Same;
    // Kept copies are never written again.
    for (&i, p) in pics.textures.iter().filter(|x| !x.1.is_copy()) {
        let bpp = if p.format == 115 { 8 } else { 4 };
        let (w, row) = (p.width as usize * bpp, p.row as usize * bpp);
        match look(p.fd, p.size) {
            None => all = Sources::Unknown,
            Some(b) if b.chunks(row).take(p.height as usize).map(|r| &r[..w]).ne(ui.textures[i].bytes.chunks(w)) => return Sources::Moved,
            Some(_) => {}
        }
    }
    all
}

/// `ui` again after it came out equal by copies: with its shared sources in place, into memory of ours shaped as iOS's own target where that is
/// one we have words for. `theirs` is Vulkan's picture, `before` the earlier one of a pass that loads it, both without gaps. `submit` is asked
/// last, with the job: it writes the log and may refuse. `done`: our job ended, and iOS's pictures are not looked at any more; the comparing
/// is still to come.
#[allow(clippy::too_many_arguments)]
pub fn beside(m: &Maker, rec: &Arc<PassRecord>, plan: &Plan, ui: &Ui, theirs: &[u8], before: Option<&[u8]>, look: &Look<'_>,
    submit: &mut dyn FnMut(&Prepared, &Pictures) -> Result<(), No>, done: &mut dyn FnMut()) -> End {
    let made = pictures(rec, plan).and_then(|pics| {
        if pics.textures.is_empty() && pics.target.is_err() {
            return no("shared-none", "nothing of the pass is in shared memory");
        }
        let job = prepare(m, ui, &pics, rec)?;
        if sources(look, &pics, ui) == Sources::Moved {
            return no("shared-moved", "a texture's memory does not hold what the pass sampled: written since, or Vulkan's writes are not visible");
        }
        submit(&job, &pics)?;
        Ok((job, pics))
    });
    let (mut job, pics) = match made {
        Ok(x) => x,
        Err(why) => return End::NotDrawn(why),
    };
    let row = 4 * ui.width as usize;
    if let Err(why) = job.submit(None, before.map(|b| (b, row)), rec) {
        return End::Over(why);
    }
    lap("job");
    let held = sources(look, &pics, ui);
    lap("look");
    done();
    let stride = 4 * job.desc.row_pixels() as usize;
    match job.kicker.picture(stride * ui.height as usize) {
        Ok(b) => {
            let mut ours: Vec<u8> = b.chunks_exact(stride).flat_map(|r| &r[..row]).copied().collect();
            if ui.undefined { uipass::unmark(theirs, &mut ours, 4); }
            End::Compared(difference(theirs, &ours, ui.width), held)
        }
        Err(e) => End::Over(format!("no picture: {e}")),
    }
}

/// Vulkan's side of a pass whose pictures Smelt writes: iDroid's to give (SHARED-TARGETS.md, "What iDroid must add").
pub trait Turn {
    /// Whether Vulkan drew the pass itself: our job then draws the same over it, and may not load what is there.
    fn vulkan_drew(&self) -> bool;
    /// Waits until all of Vulkan's work before the turn is done and it has handed the pictures over.
    fn wait(&self, most: Duration) -> Result<(), String>;
    /// Our end of it: Vulkan takes the pictures back and goes on. Called once, whatever happened.
    fn done(&self, end: TurnEnd);
}

/// What iOS's target holds as Vulkan goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnEnd {
    /// Our picture.
    Drawn,
    /// What Vulkan left there: nothing was submitted.
    Untouched,
    /// Perhaps part of a picture: the job hung, came late, or its import was refused. Vulkan is not kept waiting for it.
    Broken,
}

/// Ends the turn on every way out.
struct Held<'a>(&'a dyn Turn, TurnEnd);

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.0.done(self.1);
    }
}

/// Draws `ui` into iOS's own image. `turn`: None is refused. `equal`: a pass of its shape came out equal in this process ([`beside`]). While the
/// turn lasts no copy recorded behind it is ever ready (their command buffer is held for us), so every texture must be in shared memory, or have
/// a copy that the turn brought.
pub fn into(m: &Maker, rec: &Arc<PassRecord>, plan: &Plan, ui: &Ui, equal: bool, turn: Option<&dyn Turn>) -> End {
    let Some(turn) = turn else { return End::NotDrawn(No("shared-fence".into(), "nothing orders Vulkan's work and ours".into())) };
    let mut held = Held(turn, TurnEnd::Untouched);
    let made = pictures(rec, plan).and_then(|pics| {
        let target = pics.target.clone()?;
        if !equal {
            return no("shared-unproved", "no pass of this shape came out equal yet");
        }
        if ui.load && turn.vulkan_drew() {
            return no("shared-load", "Vulkan drew the pass already: loading that would blend it twice");
        }
        if let Some(i) = (0..plan.textures.len()).find(|i| !pics.textures.contains_key(i) && rec.textures[&plan.textures[*i].0].late.is_none()) {
            return no("shared-copy", format!("texture {i} is not in shared memory"));
        }
        let job = prepare(m, ui, &pics, rec)?;
        turn.wait(TURN_WAIT).map_err(|e| No("shared-fence".into(), e))?;
        Ok((job, target.fd))
    });
    let (mut job, fd) = match made {
        Ok(x) => x,
        Err(why) => return End::NotDrawn(why),
    };
    held.1 = TurnEnd::Broken;
    match job.submit(Some(fd), None, rec) {
        Ok(()) => {
            held.1 = TurnEnd::Drawn;
            End::Drawn
        }
        Err(why) => End::Over(why),
    }
}

/// [`Look`] on the phone: a read-only map of the dma-buf, between the kernel's begin and end of CPU access.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn look(fd: i32, size: u64) -> Option<Vec<u8>> {
    use std::ffi::c_void;
    unsafe extern "C" {
        fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut c_void;
        fn munmap(addr: *mut c_void, len: usize) -> i32;
        fn ioctl(fd: i32, request: std::ffi::c_ulong, ...) -> i32;
    }
    // linux/dma-buf.h: DMA_BUF_IOCTL_SYNC, `_IOW('b', 0, struct dma_buf_sync)`; READ 1, START 0, END 4.
    const SYNC: std::ffi::c_ulong = 0x4008_6200;
    let sync = |flags: u64| {
        // SAFETY: the kernel reads the 8 bytes.
        unsafe { ioctl(fd, SYNC, &flags as *const u64) == 0 }
    };
    let n = usize::try_from(size).ok()?;
    // SAFETY: a new mapping, PROT_READ, MAP_SHARED, of a descriptor the caller's record keeps open.
    let p = unsafe { mmap(std::ptr::null_mut(), n, 1, 1, fd, 0) };
    if p == !0usize as *mut c_void {
        return None;
    }
    let mut out = None;
    if sync(1) {
        let mut v = vec![0u8; n];
        // SAFETY: `n` mapped bytes; the GPU may write them meanwhile, which a byte copy takes as it finds.
        unsafe { std::ptr::copy_nonoverlapping(p as *const u8, v.as_mut_ptr(), n) };
        out = sync(1 | 4).then_some(v);
    }
    // SAFETY: the mapping made above.
    unsafe { munmap(p, n) };
    out
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub fn look(_: i32, _: u64) -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::pvrexec::PvrExecutor;
    use crate::uilive::tests::{fixed, record, sampled};
    use crate::uipass::tests::base;
    use crate::uipass::{Sampler, Texture};
    use reims_vgpu_vulkan::offload::{RecAttachment, SharedPicture};
    use smelt_kmd::abi::{Call, DrmVersion, InImportDmaBuf, InMap, InRender};
    use smelt_kmd::transport::Recorder;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::mem::offset_of;
    use std::path::PathBuf;
    use std::sync::Mutex;

    const IMAGES: u64 = 0xf0_4001_0000;
    const TARGET_FD: i32 = 30;
    const SOURCE_FD: i32 = 40;

    /// What a fake kernel saw.
    #[derive(Default)]
    pub(crate) struct Log {
        opened: u32,
        /// Descriptor, GPU address, bytes mapped.
        pub(crate) imported: Vec<(i32, u64, u64)>,
        /// TA and 3D command of each submit.
        pub(crate) kicks: Vec<(Vec<u32>, Vec<u32>)>,
        /// In order: "wait", "import FD", "kick", "done END".
        pub(crate) order: Vec<String>,
    }
    pub(crate) type Seen = Arc<Mutex<Log>>;

    /// smelt-kmd's `Recorder` with dma-bufs of known sizes; one without a size is refused.
    struct Kernel(Recorder, HashMap<i32, u64>, Seen, RefCell<HashMap<u64, i32>>);

    impl smelt_kmd::Transport for Kernel {
        fn drm_version(&self, v: &mut DrmVersion) -> Result<(), i32> { self.0.drm_version(v) }
        fn bridge(&self, call: &Call, input: &[u8], output: &mut [u8]) -> Result<(), i32> {
            let u64_at = |at: usize| u64::from_le_bytes(input[at..at + 8].try_into().unwrap());
            let i32_at = |at: usize| i32::from_le_bytes(input[at..at + 4].try_into().unwrap());
            let mut log = self.2.lock().unwrap();
            match (call.group, call.func) {
                (11, 0) => {
                    let fd = i32_at(offset_of!(InImportDmaBuf, fd));
                    log.order.push(format!("import {fd}"));
                    let size = *self.1.get(&fd).ok_or(22)?;
                    self.0.bridge(call, input, output)?;
                    output[8..16].copy_from_slice(&size.to_le_bytes());
                    self.3.borrow_mut().insert(u64::from_le_bytes(output[16..24].try_into().unwrap()), fd);
                    return Ok(());
                }
                (6, 16) => if let Some(&fd) = self.3.borrow().get(&u64_at(offset_of!(InMap, pmr))) {
                    log.imported.push((fd, u64_at(offset_of!(InMap, addr)), u64_at(offset_of!(InMap, len))));
                },
                (130, 10) => {
                    let cmd = |p, n| {
                        // SAFETY: the caller's command bytes, alive during the call.
                        let b = unsafe { std::slice::from_raw_parts(u64_at(p) as *const u8, i32_at(n) as usize) };
                        b.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()
                    };
                    log.kicks.push((cmd(offset_of!(InRender, cmd_ta), offset_of!(InRender, size_ta)), cmd(offset_of!(InRender, cmd_3d), offset_of!(InRender, size_3d))));
                    log.order.push("kick".into());
                }
                _ => {}
            }
            self.0.bridge(call, input, output)
        }
        fn map(&self, pmr: u64, size: usize) -> Result<*mut u8, i32> { self.0.map(pmr, size) }
        // SAFETY: the caller's contract.
        unsafe fn unmap(&self, ptr: *mut u8, size: usize) { unsafe { self.0.unmap(ptr, size) } }
        fn open_timeline(&self, name: &[u8; 32]) -> Result<i32, i32> { self.0.open_timeline(name) }
        fn poll(&self, fd: i32, timeout_ms: i32) -> Result<bool, i32> { self.0.poll(fd, timeout_ms) }
        fn close(&self, fd: i32) { self.0.close(fd) }
    }

    /// A kicker on a fake kernel that knows these dma-bufs; `hangs`: no fence ever signals.
    pub(crate) fn kicker(dir: &std::path::Path, base: &IosBase, sizes: &[(i32, u64)], hangs: bool) -> (ReplayKicker, Seen) {
        let (seen, sizes): (Seen, HashMap<_, _>) = (Seen::default(), sizes.iter().copied().collect());
        let s = seen.clone();
        let p = unsafe { std::alloc::alloc_zeroed(std::alloc::Layout::from_size_align(ROOM as usize, 0x4000).unwrap()) };
        // SAFETY: leaked, so mapped for good, and used by nothing else.
        let region = unsafe { HostRegion::new(p, ROOM as usize, None) };
        let mut exec = PvrExecutor::new(Box::new(move || {
            s.lock().unwrap().opened += 1;
            let r = Recorder::new(false);
            Ok(Box::new(Kernel(if hangs { r.unsignalled() } else { r }, sizes.clone(), s.clone(), Default::default())))
        }), dir.into(), Default::default(), region);
        (exec.hang_us, exec.total_us) = (u64::MAX, u64::MAX);
        let mut desc = Desc::new(Target { width: 780, height: 1740, tiling: Tiling::Linear, format: Format::Bgra8 });
        desc.layout.image = ReplayKicker::target_va_for(base);
        (ReplayKicker::new(Arc::new(exec), desc, Default::default(), base).unwrap(), seen)
    }

    fn picture(id: u64, fd: i32, format: i32, width: u32, height: u32, row: u32, bpp: u64) -> SharedPicture {
        let bytes_per_row = row as u64 * bpp;
        SharedPicture { id, fd, offset: 0, bytes_per_row, size: (bytes_per_row * height as u64).next_multiple_of(0x1000), format, width, height }
    }

    /// A kept copy is placed once, however often it is asked for, and the ones used longest ago go.
    #[test]
    fn kept_levels_are_placed_once() {
        let mut made = 0;
        let mut get = |n: u64, len: usize| placed(n, || { made += 1; Some(vec![n as u8; len]) }).unwrap();
        let first = get(1, 64);
        assert!(first.0 == PLACED | 1 && Arc::ptr_eq(&get(1, 64).1, &first.1));
        get(2, PLACED_MOST - 100);
        get(1, 64);
        get(3, 100);
        assert!(Arc::ptr_eq(&get(1, 64).1, &first.1), "2 went, which was used before 1");
        get(2, PLACED_MOST - 100);
        assert_eq!(made, 4);
        assert!(placed(4, || None).is_none());
    }

    /// Without a session there is nobody to hold them.
    #[cfg(feature = "turn")]
    #[test]
    fn levels_are_not_kept_without_a_session() {
        use reims_vgpu_vulkan::offload::{Late, LateBytes};
        let late = Late::default();
        late.recorded(LateBytes::new(0, 0, 0, Arc::new(())).with_kept(7));
        late.ready();
        let mut t = RecTexture::default();
        (t.late, t.pixel_format, t.width, t.height) = (Some(late), 80, 64, 64);
        assert!(!is_placed(&t, 2));
    }

    /// The pass of `uilive`'s tests into a shared `w` x `h` target in rows of `row`, its one texture shared in rows of 48 (40x20, RGBA16F).
    pub(crate) struct Case { pub(crate) dir: PathBuf, pub(crate) base: IosBase, pipes: Pipes, pub(crate) rec: PassRecord, pipe: uipass::Pipe, reload: Reload }

    pub(crate) fn case(w: u32, h: u32, row: u32) -> Option<Case> {
        let (Some((dir, base)), Some((p, found))) = (base(), fixed()) else { println!("SKIP: no pm4 or grabs"); return None };
        let mut pipes = Pipes::default();
        let mut pipe = pipes.add(&found, crate::bridge::push(p.push.as_ref().unwrap())).unwrap();
        // The captures these tests compare with (captri's) keep colour 0 at tile word 0, and the reload program writes it there.
        // iOS's own programs write word 2: `uipass`'s `the_pixel_programs_write_the_word_their_pass_stores`.
        pipe.colour0 = Some(0);
        let mut rec = record(&p, w as u64, h as u64, vec![0x5a; (w * h * 4) as usize]);
        rec.textures.get_mut(&1).unwrap().shared = Some(picture(100, TARGET_FD, 44, w, h, row, 4));
        rec.textures.get_mut(&3).unwrap().shared = Some(picture(101, SOURCE_FD, 97, 40, 20, 48, 8));
        Some(Case { dir, base, pipes, rec, pipe, reload: Reload([((BGRA8, 0), vec![1; 19])].into()) })
    }

    impl Case {
        /// As `uilive` makes them of a record.
        pub(crate) fn made(&self) -> (Arc<PassRecord>, Plan, Ui) {
            let rec = Arc::new(self.rec.clone());
            let plan = crate::uilive::plan(&rec, sampled).unwrap();
            let textures = plan.textures.iter().map(|&(id, word, swizzle)| {
                let t = &rec.textures[&id];
                let b = t.late.as_ref().unwrap().wait(Duration::ZERO).unwrap();
                // SAFETY: `len` bytes that live as long as `b`.
                let bytes = unsafe { std::slice::from_raw_parts(b.address as *const u8, b.len) }.to_vec();
                Texture { format: t.pixel_format as u32, swizzle, width: t.width as u32, height: t.height as u32, word, levels: 1, bytes: Arc::new(bytes) }
            }).collect();
            let samplers = plan.samplers.iter().map(|s| Sampler { entries: [[0x8000_0fff, 0x0012_4500, 0, 0]; 3], word: s.0.word }).collect();
            let ui = Ui { width: plan.width, height: plan.height, format: BGRA8, load: plan.load, undefined: plan.undefined, clear: plan.clear, pipes: vec![self.pipe.clone(); plan.pipelines.len()], draws: plan.draws.clone(),
                buffers: plan.buffers.iter().map(|b| Arc::new(rec.buffers[b].bytes().unwrap())).collect(), textures, samplers };
            (rec, plan, ui)
        }
        pub(crate) fn maker<'a>(&'a self, kicker: &'a ReplayKicker) -> Maker<'a> {
            Maker { kicker, base: &self.base, pipes: &self.pipes, reload: Some(&self.reload) }
        }
        pub(crate) fn sizes(&self) -> Vec<(i32, u64)> {
            [1, 3].iter().map(|t| self.rec.textures[t].shared.unwrap()).map(|s| (s.fd, s.size)).collect()
        }
        pub(crate) fn load(&mut self) {
            self.rec.colors[0] = RecAttachment { load: 1, ..self.rec.colors[0] };
        }
    }

    fn rd(s: &Snapshot, a: u64, n: usize) -> Vec<u32> {
        let (i, k) = s.find(a, n).unwrap_or_else(|| panic!("{a:#x}"));
        s.bufs[i].words[k..k + n].to_vec()
    }

    fn data() -> PathBuf {
        PathBuf::from(std::env::var("PVRSP").unwrap_or_default())
    }

    /// A pass into a shared target against the vendor's own into an AHardwareBuffer of that size and row, with iOS's attachments: the TA and 3D
    /// commands but for where things lie, the target's image states, the end-of-tile and partial-render programs.
    #[test]
    fn a_shared_target_has_the_vendors_words() {
        for (dir, w, h, row) in [("capshare2", 100, 36, 128), ("capshare2", 300, 300, 320), ("capshare1", 780, 1740, 800)] {
            for load in [false, true] {
                let run = format!("ap3_{}_{w}x{h}", if load { "ld" } else { "clr" });
                let Ok(cap) = Snapshot::load_capture(&data().join(dir).join("out"), &run) else { return println!("SKIP: no {run}") };
                let Some(mut c) = case(w, h, row) else { return };
                if load { c.load() }
                let (rec, plan, ui) = c.made();
                let (k, _) = kicker(&c.dir, &c.base, &[], false);
                let p = prepare(&c.maker(&k), &ui, &pictures(&rec, &plan).unwrap(), &rec).unwrap();
                let differ = |a: &[u32], b: &[u32]| (0..a.len()).filter(|&i| a[i] != b[i]).map(|i| 4 * i).collect::<Vec<_>>();
                // The PDS data of render, background and end of tile; the buffer at TA +0x10 = 3D +0x90, the state record, the sync address.
                let d3 = differ(&p.snap.parts["3D"], &cap.parts["3D"]);
                assert!(d3.iter().all(|o| [0x54, 0x90, 0x1d0, 0x1e8].contains(o)), "{run}: 3D {d3:x?}");
                let ta = differ(&p.ta, &cap.parts["TA"]);
                assert!(ta.iter().all(|o| [0x10, 0x18, 0xa0].contains(o)), "{run}: TA {ta:x?}");
                let state = |s: &Snapshot, a: u64| { let mut w = rd(s, a, 10); w[2] = 0; w };
                let theirs = state(&cap, 0xf0_4001_1000);
                let mut ours = build::target_state(&p.desc).words[..8].to_vec();
                assert_eq!((ours[2], ours[3] & 0xff), (0x0080_0000, 0x80), "the target's address");
                ours[2] = 0;
                assert_eq!(ours, theirs[..8], "{run}");
                if load {
                    for a in [0, 0x40] {
                        assert_eq!((state(&p.snap, uipass::LOAD_STATE + a), &theirs), (state(&cap, 0xf0_4001_1000 + a), &theirs), "{run}");
                    }
                }
                // Programs: the target's address aside (the first two words), and the partial-render buffer's (words 2 and 3).
                let n = 1 + (0..64).position(|i| rd(&cap, passes::EOT_USC_VA + 4 * i, 1)[0] == 0x8000_031c).unwrap();
                assert_eq!(rd(&p.snap, smelt_cmd::fixed::U_EOR, n)[2..], rd(&cap, passes::EOT_USC_VA, n)[2..], "{run}: end of tile");
                let theirs = 0xe0_0000_0000 + 4 * rd(&cap, 0xda_0001_d980, 1)[0] as u64;
                let (a, b) = (rd(&p.snap, c.base.places.pr_usc, 15), rd(&cap, theirs, 15));
                assert_eq!((&a[..2], &a[4..]), (&b[..2], &b[4..]), "{run}: partial render");
                println!("SHARED {run}: 3D differs at {d3:x?}, TA at {ta:x?}: addresses");
            }
        }
    }

    /// The image entry of a shared source against each capture of a sampled AHardwareBuffer: the address aside, every word.
    #[test]
    fn a_shared_source_has_the_vendors_entry() {
        let out = data().join("capshare1/out");
        let Ok(jobs) = std::fs::read_to_string(data().join("capshare1/jobs.txt")) else { return println!("SKIP: no capshare1") };
        let Some(mut c) = case(64, 48, 64) else { return };
        // Not a target we have: the source alone is looked at.
        c.rec.textures.get_mut(&1).unwrap().shared = None;
        let (mut n, mut refused) = (0, 0);
        for l in jobs.lines().filter(|l| l.starts_with("as_")) {
            let kv = |k: &str| l.split(' ').find_map(|x| x.strip_prefix(k)).unwrap();
            let run = l.split(' ').next().unwrap();
            let (w, h): (u32, u32) = (kv("texw=").parse().unwrap(), kv("texh=").parse().unwrap());
            let text = std::fs::read_to_string(out.join(format!("{run}.out"))).unwrap();
            let f: Vec<&str> = text.lines().find(|l| l.starts_with("AHB texture")).unwrap().split(' ').collect();
            let row: u32 = f[1 + f.iter().position(|x| *x == "stride").unwrap()].parse().unwrap();
            let (format, vk, bpp) = match kv("texfmt=") { "bgra8" => (80, 44, 4), "rgba8" => (70, 37, 4), "rgba16f" => (115, 97, 8), "bgra8srgb" => (81, 50, 4), f => panic!("{f}") };
            let t = c.rec.textures.get_mut(&3).unwrap();
            (t.pixel_format, t.width, t.height) = (format, w as u64, h as u64);
            t.shared = Some(picture(101, SOURCE_FD, vk, w, h, row, bpp as u64));
            if format == 81 {
                assert_eq!(Picture::of(t).unwrap_err().0, "shared-format");
                refused += 1;
                continue;
            }
            t.late = Some({
                use reims_vgpu_vulkan::offload::{Late, LateBytes};
                let (keep, late) = (Arc::new(vec![0u8; (w * h * bpp) as usize]), Late::default());
                late.recorded(LateBytes::new(keep.as_ptr() as usize, keep.len(), (w * bpp) as usize, keep.clone()));
                late.ready();
                late
            });
            let (rec, plan, ui) = c.made();
            let (k, _) = kicker(&c.dir, &c.base, &[], false);
            let p = prepare(&c.maker(&k), &ui, &pictures(&rec, &plan).unwrap(), &rec).unwrap();
            let cap = Snapshot::load_capture(&out, run).unwrap();
            let (mut a, mut b) = (rd(&p.snap, IMAGES + 0x40, 8), rd(&cap, 0xf0_0001_0020, 8));
            assert_eq!((a[2] as u64 | ((a[3] & 0xff) as u64) << 32, p.textures.len()), (p.textures[0].0, 1));
            (a[2], b[2]) = (0, 0);
            assert_eq!(a, b, "{run}");
            n += 1;
        }
        println!("SHARED {n} sources as captured, {refused} sRGB refused");
        assert!(n >= 12);
    }

    /// The whole way: the pictures are mapped whole at the job's addresses, in one submit into our own memory, and compared.
    #[test]
    fn a_pass_is_drawn_from_shared_sources_beside() {
        let Some(c) = case(100, 36, 128) else { return };
        let (rec, plan, ui) = c.made();
        let (k, seen) = kicker(&c.dir, &c.base, &c.sizes(), false);
        let (theirs, now) = (vec![0x5a; 100 * 36 * 4], RefCell::new(vec![0u8; 0x2000]));
        for (y, r) in ui.textures[0].bytes.chunks(40 * 8).enumerate() {
            now.borrow_mut()[y * 48 * 8..][..r.len()].copy_from_slice(r);
        }
        let look = |fd: i32, size: u64| { assert_eq!((fd, size), (SOURCE_FD, 0x2000)); Some(now.borrow().clone()) };
        let (mut asked, mut done) = (0, 0);
        let mut go = |theirs: &[u8], look: &Look<'_>| beside(&c.maker(&k), &rec, &plan, &ui, theirs, None, look, &mut |_, _| { asked += 1; Ok(()) }, &mut || done += 1);
        assert_eq!(go(&theirs, &look), End::Compared(difference(&theirs, &theirs, 100), Sources::Same));
        {
            let log = seen.lock().unwrap();
            assert_eq!(log.imported, [(SOURCE_FD, GUEST_WINDOW.0, 0x2000)], "the source alone; the target is ours");
            assert_eq!((log.kicks.len(), log.kicks[0].0[0x84 / 4], log.kicks[0].1[0x10c / 4]), (1, 39 << 16 | 103, 127));
        }
        // A pixel of the last row, which lies behind the longer rows.
        let mut other = theirs.clone();
        other[(35 * 100 + 99) * 4] = 0;
        let End::Compared(d, Sources::Unknown) = go(&other, &|_, _| None) else { panic!() };
        assert_eq!((d.pixels, d.first), (1, Some((99, 35))));
        // Written over since: no submit.
        now.borrow_mut()[7] ^= 1;
        assert!(matches!(go(&theirs, &look), End::NotDrawn(No(w, _)) if w == "shared-moved"));
        assert_eq!((asked, done, seen.lock().unwrap().kicks.len()), (2, 2, 2), "the end of each job is told, and of nothing else");
        assert_eq!(beside(&c.maker(&k), &rec, &plan, &ui, &theirs, None, &|_, _| None, &mut |_, _| no("shared-over", ""), &mut || panic!()), End::NotDrawn(No("shared-over".into(), "".into())));
        assert_eq!(seen.lock().unwrap().kicks.len(), 2);
    }

    /// Each thing a shared picture must not be, under its own name.
    #[test]
    fn what_a_picture_must_not_be_is_refused_by_name() {
        let Some(c) = case(780, 1740, 800) else { return };
        let (_, plan, ui) = c.made();
        type Change = dyn Fn(&mut PassRecord);
        let class = |change: &Change| {
            let mut r = c.rec.clone();
            change(&mut r);
            pictures(&r, &plan).map(|p| p.target.map(|_| ()).err().map(|n| n.0).unwrap_or_default()).unwrap_or_else(|n| n.0)
        };
        fn at(t: u64, f: impl Fn(&mut SharedPicture) + 'static) -> Box<Change> {
            Box::new(move |r| f(r.textures.get_mut(&t).unwrap().shared.as_mut().unwrap()))
        }
        assert_eq!(class(&|_| ()), "");
        for t in [1, 3] {
            for (want, f) in [
                ("shared-pitch", at(t, |s| s.bytes_per_row -= 1)),
                ("shared-pitch", at(t, |s| s.bytes_per_row = s.width as u64 * 4 - 4)),
                ("shared-length", at(t, |s| s.size -= 0x1000)),
                ("shared-length", at(t, |s| s.size += 0x800)),
                ("shared-offset", at(t, |s| s.offset = 0x1000)),
                ("shared-format", at(t, |s| s.format = 50)),
                ("shared-size", at(t, |s| s.width -= 1)),
                ("shared-fd", at(t, |s| s.fd = -1)),
            ] {
                assert_eq!(class(&*f), want, "texture {t}");
            }
            assert_eq!(class(&move |r| r.textures.get_mut(&t).unwrap().pixel_format = 81), "shared-format", "sRGB in longer rows: one capture");
            assert_eq!(class(&move |r| r.textures.get_mut(&t).unwrap().pixel_format = 55), "shared-format");
        }
        // RGBA8 has words as a source, and as a target alone, not with iOS's attachments.
        let rgba8 = |r: &mut PassRecord| { let t = r.textures.get_mut(&1).unwrap(); t.pixel_format = 70; t.shared.as_mut().unwrap().format = 37 };
        assert_eq!(class(&rgba8), "shared-target-format");
        assert_eq!(class(&|r| { let t = r.textures.get_mut(&1).unwrap(); t.width = 640; t.shared.as_mut().unwrap().width = 640 }), "shared-target-size");
        assert_eq!(class(&|r| r.textures.get_mut(&1).unwrap().shared = None), "shared-none");
        // Another texture over the target's memory.
        assert_eq!(class(&|r| r.textures.get_mut(&3).unwrap().shared.as_mut().unwrap().id = 100), "shared-loop");
        assert!(nameable(0x80_03ff_f000).is_ok() && nameable(0x80_0400_0000).is_err() && nameable(0x80_0080_0800).is_err());
        // A record that says one thing and a plan that says another.
        let (k, seen) = kicker(&c.dir, &c.base, &[], false);
        let rec = Arc::new(c.rec.clone());
        let mut pics = pictures(&rec, &plan).unwrap();
        pics.textures.get_mut(&0).unwrap().width = 39;
        assert_eq!(prepare(&c.maker(&k), &ui, &pics, &rec).err().unwrap().0, "shared-size");
        assert_eq!(seen.lock().unwrap().opened, 0);
    }

    /// A refused import, by the kernel or for its length, is the end: no submit, no further connection, and the pictures stay held.
    #[test]
    fn nothing_follows_a_refused_import() {
        let Some(c) = case(100, 36, 128) else { return };
        let (rec, plan, ui) = c.made();
        let theirs = vec![0x5a; 100 * 36 * 4];
        for sizes in [vec![], vec![(SOURCE_FD, 0x3000u64)], vec![(SOURCE_FD, 0x1000)]] {
            let (k, seen) = kicker(&c.dir, &c.base, &sizes, false);
            let before = Arc::strong_count(&rec);
            let go = || beside(&c.maker(&k), &rec, &plan, &ui, &theirs, None, &|_, _| None, &mut |_, _| Ok(()), &mut || ());
            let End::Over(why) = go() else { panic!() };
            assert!(why.contains("Kmd"), "{why}");
            assert!(k.exec.hung() && Arc::strong_count(&rec) > before, "held for good");
            let End::Over(why) = go() else { panic!() };
            assert!(why.contains("Hung"), "{why}");
            let log = seen.lock().unwrap();
            assert_eq!((log.opened, log.kicks.len(), log.imported.len()), (1, 0, 0), "{sizes:?}");
        }
    }

    /// A picture where the job has something of its own: refused before a connection is opened (shadow125's page).
    #[test]
    fn no_job_goes_out_with_a_page_under_a_picture() {
        let Some(c) = case(100, 36, 128) else { return };
        let (rec, plan, ui) = c.made();
        let (mut k, seen) = kicker(&c.dir, &c.base, &c.sizes(), false);
        let p = prepare(&c.maker(&k), &ui, &pictures(&rec, &plan).unwrap(), &rec).unwrap();
        let bad = vec![(0x80_1100_0000, p.textures[0].1.clone())];
        assert!(matches!(k.kick_beside(&p.desc, &p.snap, p.ta.clone(), &bad, &[], None, None), Err(Step::Refuse(w)) if w.contains("lies under a texture")));
        assert_eq!((seen.lock().unwrap().opened, k.exec.hung()), (0, false));
        // The check says so too, and holds each entry to its picture.
        let mut out = Outside { own_size: true, textures: [(0, Span { va: GUEST_WINDOW.0, size: 0x2000, row: 48, placed: false })].into(), tight: false };
        let job = uipass::build_beside(&c.base, &c.pipes, &ui, None, &out).unwrap();
        let hidden = crate::pvrexec::reserved(&p.desc);
        let check = |s: &Snapshot, out: &Outside| uipass::check_beside(&c.base, s, &job, &ui, &c.pipes, &p.desc, &hidden, out).map(|_| ()).err().unwrap_or_default();
        assert_eq!(check(&p.snap, &out), "");
        for (i, x) in [(2, 0x1_0000), (3, 1), (3, 1 << 14)] {
            let mut s = p.snap.clone();
            let (b, at) = s.find(IMAGES + 0x40, 8).unwrap();
            s.bufs[b].words[at + i] ^= x;
            assert!(check(&s, &out).contains("texture"), "word {i}");
        }
        for va in [0x80_1100_0000, RELOCATED_TARGET_VA, hidden[0].0] {
            out.textures.get_mut(&0).unwrap().va = va;
            assert!(check(&p.snap, &out).contains("lies"), "{va:#x}");
        }
    }

    struct Fake { drew: bool, gives: Result<(), String>, seen: Seen, ends: RefCell<Vec<TurnEnd>> }
    impl Turn for Fake {
        fn vulkan_drew(&self) -> bool { self.drew }
        fn wait(&self, _: Duration) -> Result<(), String> { self.seen.lock().unwrap().order.push("wait".into()); self.gives.clone() }
        fn done(&self, end: TurnEnd) { self.seen.lock().unwrap().order.push(format!("done {end:?}")); self.ends.borrow_mut().push(end) }
    }

    /// Into iOS's image: Vulkan done, then the imports and the submit, then Vulkan again; and it goes on however ours ends.
    #[test]
    fn the_guests_own_image_is_written_in_its_turn_alone() {
        let Some(mut c) = case(780, 1740, 800) else { return };
        let turn = |seen: &Seen, drew, gives| Fake { drew, gives, seen: seen.clone(), ends: Default::default() };
        let (rec, plan, ui) = c.made();
        let (k, seen) = kicker(&c.dir, &c.base, &c.sizes(), false);
        k.exec.fill_target(0x11).unwrap();
        let class = |e: End| match e { End::NotDrawn(n) => n.0, e => format!("{e:?}") };
        assert_eq!(class(into(&c.maker(&k), &rec, &plan, &ui, true, None)), "shared-fence");
        let t = turn(&seen, true, Ok(()));
        assert_eq!(into(&c.maker(&k), &rec, &plan, &ui, true, Some(&t)), End::Drawn);
        let order = std::mem::take(&mut seen.lock().unwrap().order);
        assert_eq!(order, ["wait", "import 30", "import 40", "kick", "done Drawn"]);
        assert_eq!(seen.lock().unwrap().imported, [(TARGET_FD, RELOCATED_TARGET_VA, 0x55_0000), (SOURCE_FD, GUEST_WINDOW.0, 0x2000)]);
        assert!(k.exec.target_bytes(ROOM as usize).unwrap().iter().all(|&b| b == 0x11), "our own target is not touched");
        // Refused: nothing submitted, and the turn ends at once.
        let refused = |c: &Case, equal: bool, drew: bool, gives: Result<(), String>| {
            let (rec, plan, ui) = c.made();
            let t = turn(&seen, drew, gives);
            let n = class(into(&c.maker(&k), &rec, &plan, &ui, equal, Some(&t)));
            assert_eq!(*t.ends.borrow(), [TurnEnd::Untouched], "{n}");
            n
        };
        assert_eq!(refused(&c, false, true, Ok(())), "shared-unproved");
        assert_eq!(refused(&c, true, true, Err("no hand-over".into())), "shared-fence");
        let mut bare = (*rec).clone();
        let source = bare.textures.get_mut(&3).unwrap();
        (source.shared, source.late) = (None, None);
        let t = turn(&seen, true, Ok(()));
        assert_eq!(class(into(&c.maker(&k), &Arc::new(bare), &plan, &ui, true, Some(&t))), "shared-copy", "nothing brought a copy");
        assert_eq!(*t.ends.borrow(), [TurnEnd::Untouched]);
        c.load();
        assert_eq!(refused(&c, true, true, Ok(())), "shared-load");
        assert_eq!(seen.lock().unwrap().kicks.len(), 1);
        // Vulkan left the pass out: what is there is loaded in place.
        let (rec, plan, ui) = c.made();
        let t = turn(&seen, false, Ok(()));
        assert_eq!(into(&c.maker(&k), &rec, &plan, &ui, true, Some(&t)), End::Drawn);
        // A hang, and a refused target.
        for (sizes, hangs, kicks) in [(c.sizes(), true, 1), (vec![], false, 0)] {
            let (k, seen) = kicker(&c.dir, &c.base, &sizes, hangs);
            let (t, before) = (turn(&seen, false, Ok(())), Arc::strong_count(&rec));
            assert!(matches!(into(&c.maker(&k), &rec, &plan, &ui, true, Some(&t)), End::Over(_)));
            assert_eq!((t.ends.borrow().as_slice(), seen.lock().unwrap().kicks.len()), (&[TurnEnd::Broken][..], kicks));
            assert!(k.exec.hung() && Arc::strong_count(&rec) > before);
            assert!(matches!(into(&c.maker(&k), &rec, &plan, &ui, true, Some(&t)), End::Over(w) if w.contains("Hung")));
            assert_eq!(seen.lock().unwrap().kicks.len(), kicks);
        }
    }

    /// `ui` with every texture that may be shared in a memory of its own, in rows as an AHardwareBuffer has them (multiples of 128 bytes),
    /// and a target of that kind where its size is one we have. The job, and how many pictures it maps.
    pub(crate) fn all_shared(base: &IosBase, pipes: &Pipes, kicker: &ReplayKicker, ui: &Ui) -> (Snapshot, usize, bool) {
        let of = |id: u64, format: u64, width: u32, height: u32| {
            let bpp = if format == 115 { 8 } else { 4 };
            let row = (width * bpp).next_multiple_of(128) / bpp;
            Picture { id, fd: 1, size: (row as u64 * bpp as u64 * height as u64).next_multiple_of(0x1000), row, width, height, format, offset: 0 }
        };
        let textures: BTreeMap<_, _> = ui.textures.iter().enumerate().filter(|(_, t)| [70, 80, 115].contains(&t.format))
            .map(|(i, t)| (i, of(i as u64 + 1, t.format as u64, t.width, t.height))).collect();
        let t = of(0, BGRA8, ui.width, ui.height);
        let pics = Pictures { target: t.target().map(|_| t), textures, placed: BTreeMap::new() };
        let m = Maker { kicker, base, pipes, reload: None };
        let p = prepare(&m, ui, &pics, &Arc::new(PassRecord::default())).unwrap_or_else(|e| panic!("{e:?}"));
        (p.snap, p.textures.len(), pics.target.is_ok())
    }
}
