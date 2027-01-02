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

pub mod row;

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
use crate::uisession::{Ask, Landing, Texels};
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
/// The same for blocks of memory that iOS's buffers lie in.
const BLOCK: u64 = 1 << 61;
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
        let format = u32::try_from(t.pixel_format).ok()?;
        uimips::refusal(format, w, h, levels).is_none().then_some(())?;
        let bpp = crate::uipass::texel_bytes(format)?;
        let rows = crate::uilive::wait_levels(t.late.as_ref()?, (w, h, levels, bpp), std::time::Instant::now()).ok()?;
        uimips::place(&rows, w, h, levels, bpp).ok()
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

// Whether a copied source counts as soon as iDroid says where it will lie ([`ToCome`]).
thread_local!(static TO_COME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
/// While it lives [`Picture::of_copy`] takes copies that did not run yet, on this thread: a job names the place and not the texels. Whoever says so sends nothing before the copy is there, and there
/// ([`row::land`]).
struct ToCome(bool);
impl ToCome {
    fn on() -> ToCome { ToCome(TO_COME.replace(true)) }
}
impl Drop for ToCome {
    fn drop(&mut self) { TO_COME.set(self.0) }
}

/// Where a copy lies, and the bytes of its rows.
fn lies(late: &reims_vgpu_vulkan::offload::Late) -> Option<(reims_vgpu_vulkan::offload::LateDmaBuf, usize)> {
    if let Ok(b) = late.wait(Duration::ZERO) { return Some((b.dmabuf?, b.bytes_per_row)) }
    #[cfg(feature = "place")]
    if TO_COME.get() { return late.place().ok().and_then(|p| Some((p.dmabuf?, p.bytes_per_row))) }
    None
}

impl Picture {
    /// The copy of `t` that a turn brought, if it lies in memory our job can map and is of one level: rows without gaps, as the job would have
    /// placed them itself, so its entry is the one of every pass drawn by copies (`uipass`). Its texels never change while the record lives.
    pub fn of_copy(t: &RecTexture, levels: u32) -> Option<Picture> {
        let (d, bytes_per_row) = lies(t.late.as_ref()?)?;
        let bpp = uipass::texel_bytes(u32::try_from(t.pixel_format).ok()?)? as u64;
        let (width, height) = (u32::try_from(t.width).ok()?, u32::try_from(t.height).ok()?);
        let need = (t.width * bpp * t.height).next_multiple_of(0x1000);
        let fits = levels == 1 && width > 0 && height > 0 && bytes_per_row as u64 == t.width * bpp && d.fd >= 0;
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
    /// By index into `Plan::buffers`: those the GPU reads where iOS wrote them ([`crate::uirings`]).
    pub rings: BTreeMap<usize, crate::uirings::Ring>,
}

/// What of `rec` lies in shared memory. A shared texture that does not fit what we know refuses the pass.
pub fn pictures(rec: &PassRecord, plan: &Plan) -> Result<Pictures, No> {
    pictures_but(rec, plan, &BTreeMap::new())
}

/// The same without the textures that an earlier pass of its row drew ([`row`]): those are pictures of ours.
pub fn pictures_but(rec: &PassRecord, plan: &Plan, drawn: &BTreeMap<usize, usize>) -> Result<Pictures, No> {
    // Its picture is a level cut out of a copy, and has no place in shared memory.
    if plan.one.is_some_and(|o| !drawn.contains_key(&o.texture)) { return no("ui-chain-turn", "the level before of its own texture comes by copies alone") }
    let t0 = rec.colors.iter().find(|c| c.index == 0).and_then(|c| rec.textures.get(&c.texture));
    let Some(t0) = t0 else { return no("shared-none", "no colour 0") };
    let (mut textures, mut placed) = (BTreeMap::new(), BTreeMap::new());
    for (i, (id, ..)) in plan.textures.iter().enumerate().filter(|x| !drawn.contains_key(&x.0)) {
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
    Ok(Pictures { target, textures, placed, rings: BTreeMap::new() })
}

/// The parts of `uilive`'s worker a job is made from.
pub struct Maker<'a> {
    pub kicker: &'a ReplayKicker,
    pub base: &'a IosBase,
    pub pipes: &'a Pipes,
    pub reload: Option<&'a Reload>,
    /// The passes' buffers stay where they are ([`crate::turn::rings`]), and `Ui::buffers` has none of their bytes.
    pub rings: bool,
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
    /// What it reads where iOS wrote it: cleaned before it goes.
    pub rings: Vec<(u64, crate::uirings::Ring)>,
    pub checked: Checked,
    /// What its draws read as vertices: for a test's GPU, which draws what it finds there.
    #[cfg(test)]
    pub(crate) reads: Vec<(u64, u64)>,
}

/// Of the job that is being sent.
#[cfg(test)]
thread_local!(pub(crate) static READS: std::cell::RefCell<Vec<(u64, u64)>> = const { std::cell::RefCell::new(Vec::new()) });
#[cfg(test)]
fn reads(p: &smelt_cmd::multi::Pass) -> Vec<(u64, u64)> { p.draws.iter().flat_map(|d| d.buffers.iter().map(|b| (b.va, b.size as u64))).collect() }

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
    // iOS's own image, or a landing buffer in rows of the pass's own.
    let (at, pass) = ((m.kicker.desc.target.width, m.kicker.desc.target.height), (ui.width, ui.height));
    let own_size = desc.is_some() || at == pass && at != uipass::target_for(ui.width, ui.height);
    let mut outside = Outside { own_size, ..Outside::default() };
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
    let mut blocks: BTreeMap<u64, (u64, Arc<HostRegion>)> = BTreeMap::new();
    for (&i, r) in &pics.rings {
        let Some(id) = r.block.block() else { return no("ui-rings", "a buffer in a block without a number") };
        let va = match blocks.get(&id) {
            Some((va, b)) if (b.ptr(), b.len()) == (r.block.ptr(), r.block.len()) => *va,
            Some(_) => return no("ui-rings", format!("block {id} is told of in two ways")),
            None => {
                let va = places.of(BLOCK | id, r.block.len() as u64).ok_or_else(|| No("shared-address".into(), format!("no {:#x} bytes free for a block of buffers", r.block.len())))?;
                blocks.insert(id, (va, Arc::clone(&r.block)));
                va
            }
        };
        outside.buffers.insert(i, (va + r.offset, r.clone()));
    }
    let kicker = m.kicker.beside(desc.unwrap_or_else(|| m.kicker.desc.clone()));
    let size = (kicker.desc.target.width, kicker.desc.target.height);
    let s = spill(size.0, size.1);
    let target = (kicker.desc.layout.image, kicker.desc.layout.image_size);
    if let Some(o) = mapped.values().map(|(va, p)| (*va, p.size)).chain([target]).find(|o| o.0 < s.0 + s.1 && s.0 < o.0 + o.1) {
        return no("shared-address", format!("{:#x}+{:#x} lies where a partial render would store {:#x}+{:#x}", o.0, o.1, s.0, s.1));
    }
    Ok(Laid { kicker, outside, textures: mapped.values().map(|(va, p)| (*va, p.region(keep))).chain(blocks.into_values()).collect(), texels })
}

/// The job of `ui` with `pics` in place, checked. `keep` is held as long as the kernel may use the pictures.
pub fn prepare(m: &Maker, ui: &Ui, pics: &Pictures, keep: &Arc<PassRecord>) -> Result<Prepared, No> {
    prepare_as(m, ui, pics, keep, false)
}

/// `anew`: past the kept jobs ([`crate::uisession::make_anew`]).
pub(crate) fn prepare_as(m: &Maker, ui: &Ui, pics: &Pictures, keep: &Arc<PassRecord>, anew: bool) -> Result<Prepared, No> {
    let refused = |e: &str| crate::uilive::no_of(e);
    let Laid { kicker, outside, textures, texels } = lay(m, ui, pics, keep)?;
    // What still goes through the job: the texels of what is not mapped.
    let copied = ui.textures.iter().enumerate().filter(|(i, _)| !outside.textures.contains_key(i)).map(|(_, t)| t.bytes.len() as u64).sum();
    crate::uisession::say("texel-bytes", copied);
    let rings: Vec<_> = outside.buffers.values().cloned().collect();
    crate::uisession::say("ring-bytes", rings.iter().map(|r| r.1.len).sum());
    lap("prepare");
    if crate::uisession::slim() {
        let make = if anew { crate::uisession::make_anew } else { crate::uisession::make_beside };
        let m = make(m.base, &kicker, m.pipes, ui, m.reload, &outside).map_err(|e| refused(&e))?;
        lap("build");
        return Ok(Prepared { kicker, desc: m.desc, #[cfg(test)] reads: reads(&m.job.pass), snap: m.job.snap, ta: m.ta, textures, texels, rings, checked: m.checked });
    }
    let job = uipass::build_beside(m.base, m.pipes, ui, m.reload, &outside).map_err(|e| refused(&e))?;
    lap("build");
    let size = (kicker.desc.target.width, kicker.desc.target.height);
    let (desc, mut snap) = kicker.finish_as(size, &job.snap, ui.load).map_err(|e| match e { Step::Refuse(e) | Step::Fault(e) => refused(&e) })?;
    lap("finish");
    let ta = if outside.own_size { round_to_8(&desc, &mut snap)? } else { vec![] };
    let checked = uipass::check_beside(m.base, &snap, &job, ui, m.pipes, &desc, &crate::pvrexec::reserved(&desc), &outside).map_err(|e| refused(&e))?;
    lap("check");
    Ok(Prepared { kicker, desc, #[cfg(test)] reads: reads(&job.pass), snap, ta, textures, texels, rings, checked })
}

impl Prepared {
    /// Submits it and waits for its fence; `ask` is asked right before the kick. [`Step::Refuse`]: nothing was sent. [`Step::Fault`] is the end of
    /// Smelt in this process, and `keep` then stays for good: the kernel or the GPU may still have the pictures.
    fn submit(&mut self, into: Option<i32>, landing: Option<&Landing>, before: Option<(&[u8], usize)>, ask: Option<&Ask>, keep: &Arc<PassRecord>) -> Result<(), Step> {
        #[cfg(test)]
        READS.set(self.reads.clone());
        // The commit is behind us, so they are what they will be.
        // What came before is not the cleaning: in cpu2 the comparing of 25 ms was told as it.
        if !self.rings.is_empty() { crate::uisession::lap("before-clean") }
        self.rings.iter().for_each(|r| r.1.clean());
        if !self.rings.is_empty() { crate::uisession::lap("rings-clean") }
        let ended = match self.kicker.kick_beside(&self.desc, &self.snap, self.ta.clone(), &self.textures, &self.texels, into, landing, before, ask) {
            Ok(Kicked { fence, .. }) => match fence.wait(Duration::ZERO) {
                FenceWait::Signalled => return Ok(()),
                f => format!("the GPU's fence {f:?}"),
            },
            Err(Step::Refuse(e)) => return Err(Step::Refuse(e)),
            Err(Step::Fault(e)) => e,
        };
        self.kicker.exec.poison_keep();
        std::mem::forget(Arc::clone(keep));
        Err(Step::Fault(ended))
    }

    /// The job with what it reads elsewhere in it, for a dump: so it can be sent again.
    pub fn whole(&self) -> std::borrow::Cow<'_, Snapshot> {
        if self.rings.is_empty() { return std::borrow::Cow::Borrowed(&self.snap) }
        let mut s = self.snap.clone();
        for (va, r) in &self.rings {
            // Whole pages; two buffers may share one.
            for page in (va & !0xfff..(va + r.len).next_multiple_of(0x1000)).step_by(0x1000) {
                if s.bufs.iter().any(|b| b.va == page) { continue }
                let block = va - r.offset;
                let whole = crate::uirings::Ring { block: r.block.clone(), offset: page - block, len: 0x1000 };
                let Some(b) = whole.read(0, 0x1000) else { continue };
                s.bufs.push(smelt_cmd::snap::Buf { va: page, flags: 0x333, words: b.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect() });
            }
        }
        std::borrow::Cow::Owned(s)
    }

    /// Our picture in the executor's own memory: `h` rows of `w` pixels, without gaps.
    fn picture(&mut self, w: u32, h: u32) -> Result<Vec<u8>, String> {
        let bpp = self.desc.target.bytes_per_pixel() as usize;
        let (stride, row) = (bpp * self.desc.row_pixels() as usize, bpp * w as usize);
        self.kicker.picture(stride * h as usize).map(|b| b.chunks_exact(stride).flat_map(|r| &r[..row]).copied().collect())
    }
}

/// How a pass on shared pictures ended.
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    /// Nothing was submitted, or ([`UNCHANGED`]) nothing of ours was seen. Vulkan draws.
    NotDrawn(No),
    /// [`beside`]: compared with Vulkan's picture; of a pass that loads, what became of what it loaded.
    Compared(Difference, Sources, Option<Loaded>),
    /// [`into`]: iOS's image holds our picture.
    Drawn,
    /// [`into`], dry: iOS's image held our picture, compared with the one the same job drew into memory of ours. Vulkan draws the pass again.
    /// For a pass that loads, what became of what it loaded.
    Dry(Difference, Option<Loaded>),
    /// [`into_against`], dry: as [`End::Dry`], but the job in memory of ours read copies of iOS's buffers, and the one in iOS's image read them where iOS wrote them.
    Against(Difference, Option<Loaded>, Bytes),
    /// Submitted, or its import refused: nothing more is submitted in this process.
    Over(String),
}

/// The class of a job into iOS's image after which it was as before: the GPU dropped the job (all3, submit 147), or the pass changes nothing (16 of
/// the 36 loading passes kept in all3).
pub const UNCHANGED: &str = "shared-unchanged";

/// A pass that loads, beside its earlier contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loaded {
    /// Pixels in which Vulkan's picture is not what was loaded. None: an equal picture of ours says nothing.
    pub changed: u64,
    /// Vulkan changed some, and ours is what was loaded: the GPU dropped the job.
    pub dropped: bool,
}

impl Loaded {
    /// Tight rows of `bpp` bytes a pixel: what was loaded, the picture to go by, and ours.
    fn of(before: &[u8], theirs: &[u8], ours: &[u8], bpp: usize) -> Loaded {
        let changed = before.chunks_exact(bpp).zip(theirs.chunks_exact(bpp)).filter(|(a, b)| a != b).count() as u64;
        Loaded { changed, dropped: changed > 0 && before == ours }
    }
}

/// What the CPU found in the buffers that a job read where iOS wrote them, beside the copies that the other job was made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bytes {
    /// Right before the job in iOS's image was sent, and right after it had ended.
    pub before: Apart,
    pub after: Apart,
    /// iDroid's copy once more, then. If it is another one now, iOS wrote and another commit brought it.
    pub copy: Apart,
    /// The copies were read at the commit, not when Vulkan had come (`turn::early`; set there): then an equal picture speaks for that, too, and a difference may be its fault.
    pub ahead: bool,
    /// Every pixel of our own picture has one colour: an equal one says nothing of what a pass that clears drew.
    pub flat: bool,
}

/// How many bytes are not those of the copy, and the first of them: the buffer's place in the plan, and the byte in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Apart {
    pub bytes: u64,
    pub first: Option<(usize, usize)>,
}

impl Apart {
    fn add(&mut self, i: usize, there: &[u8], copy: &[u8]) {
        let mut apart = (0..there.len().max(copy.len())).filter(|&k| there.get(k) != copy.get(k));
        let Some(first) = apart.next() else { return };
        self.bytes += 1 + apart.count() as u64;
        self.first = self.first.or(Some((i, first)));
    }
}

impl Bytes {
    /// The bytes in place were the copy's before and after the job. (What changed and came back in between is not seen.) Only then is a picture that differs surely ours: the GPU read something else than
    /// the CPU finds there. If not, iOS wrote meanwhile, or iDroid's copy is not what lies there; which bytes a draw reads is not known, so neither is taken for the reason, nor for harmless.
    pub fn held(&self) -> bool { self.before.bytes == 0 && self.after.bytes == 0 }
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
    submit: &mut dyn FnMut(&Prepared, &Pictures) -> Result<(), No>, ask: Option<&Ask>, done: &mut dyn FnMut()) -> End {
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
    match job.submit(None, None, before.map(|b| (b, row)), ask, rec) {
        Ok(()) => {}
        Err(Step::Refuse(why)) => return End::NotDrawn(No("shared-job".into(), why)),
        Err(Step::Fault(why)) => return End::Over(why),
    }
    lap("job");
    let held = sources(look, &pics, ui);
    lap("look");
    done();
    job.kicker.exec.ui_look_due();
    crate::uisession::done(std::mem::take(&mut job.snap));
    match job.picture(ui.width, ui.height) {
        Ok(mut ours) => {
            if ui.undefined { uipass::unmark(theirs, &mut ours, 4); }
            let loaded = before.map(|b| Loaded::of(b, theirs, &ours, 4));
            End::Compared(difference(theirs, &ours, ui.width), held, loaded)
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
    /// Whether it has, asked in passing: if so, the pictures are ours, and [`wait`](Self::wait) says so too.
    fn came(&self) -> bool { false }
    /// Waits until the turn's command buffer was committed, and says whether the bytes of the buffers it reads are final. None: nobody said so.
    fn committed(&self, _: Duration) -> Option<bool> { None }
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

/// The CPU's hands on iOS's target.
pub trait Cpu {
    /// Its bytes ([`Look`]).
    fn look(&self, fd: i32, size: u64) -> Option<Vec<u8>>;
    /// Puts [`MARK`] at these offsets.
    fn mark(&self, fd: i32, size: u64, at: &[u64]) -> bool;
    /// Every byte of it.
    fn fill(&self, fd: i32, size: u64, byte: u8) -> bool;
    /// The words at these offsets.
    fn words(&self, fd: i32, size: u64, at: &[u64]) -> Option<Vec<[u8; 4]>>;
}

/// A colour with no alpha: no picture of iOS's is expected to hold it. One that did would only be drawn by Vulkan, and stop us.
pub const MARK: [u8; 4] = [0xc5, 0x3a, 0x5c, 0];
/// The distance of the marks, in pixels: less than any tile's side.
const MARK_STEP: usize = 8;

/// Where the marks lie in a target, and where one that is loaded is looked at before and after: a grid, and its last column and row.
pub(crate) fn marks(p: &Picture) -> Vec<u64> {
    let axis = |n: u32| (0..n as u64).step_by(MARK_STEP).chain((n as usize % MARK_STEP != 1).then_some(n as u64 - 1));
    axis(p.height).flat_map(|y| axis(p.width).map(move |x| (x, y))).map(|(x, y)| p.offset + 4 * (y * p.row as u64 + x)).collect()
}

/// Draws `ui` into iOS's own image. `turn`: None is refused. `equal`: a pass of its shape came out equal in this process ([`beside`]). While the
/// turn lasts no copy recorded behind it is ever ready (their command buffer is held for us), so every texture must be in shared memory, or have
/// a copy that the turn brought. `submit` hears of the job before it goes, and may refuse it.
///
/// A signalled fence does not say that anything was drawn: the GPU drops a render that reads what is not there (shadow105). In Vulkan's stead
/// nobody else would draw the pass, so the target is looked at: a pass that clears must have covered the marks we put there right before the kick,
/// and one that loads must have changed something at the same places. If not, the turn ends `Untouched` and Vulkan draws. Marks that are left end our submits; an
/// unchanged target ([`UNCHANGED`]) may be right.
///
/// A pass with a vertex program of ours is refused, whatever it proved and dry or not: this is the one place that gives a job iOS's image, so the rule is kept here.
///
/// `dry`, in Vulkan's stead alone: the same job goes into memory of ours first, then into iOS's image, where the CPU compares the two. Vulkan
/// draws the pass whatever comes out.
///
/// `copies`: the plan's buffers out of iDroid's copy, as they are now. A dry job that reads them where iOS wrote them would else be held against itself: both of its pictures come from the same bytes, and are
/// alike if those are wrong. With this the job for memory of ours is made of the copies instead, anew, and the answer is [`End::Against`]. It costs a second making while Vulkan waits.
#[allow(clippy::too_many_arguments)]
pub fn into_against(m: &Maker, rec: &Arc<PassRecord>, plan: &Plan, ui: &Ui, equal: bool, turn: Option<&dyn Turn>, cpu: &dyn Cpu, dry: bool,
    submit: &mut dyn FnMut(&Prepared) -> Result<(), No>, copies: Option<Copies<'_>>) -> End {
    let Some(turn) = turn else { return End::NotDrawn(No("shared-fence".into(), "nothing orders Vulkan's work and ours".into())) };
    let mut held = Held(turn, TurnEnd::Untouched);
    let instead = !turn.vulkan_drew();
    let row = 4 * ui.width as usize;
    let made = pictures(rec, plan).and_then(|mut pics| {
        if m.rings { pics.rings = crate::turn::rings(rec, plan) }
        let target = pics.target.clone()?;
        if ui.pipes.iter().any(|p| p.vert.is_some()) {
            return no("shared-vert", "a vertex program of ours never draws into iOS's image");
        }
        if !equal {
            return no("shared-unproved", "no pass of this shape came out equal yet");
        }
        if ui.load && !instead {
            return no("shared-load", "Vulkan drew the pass already: loading that would blend it twice");
        }
        if dry && !instead {
            return no("shared-dry", "only before Vulkan's pass, which then covers what we drew");
        }
        if let Some(i) = (0..plan.textures.len()).find(|i| !pics.textures.contains_key(i) && rec.textures[&plan.textures[*i].0].late.is_none()) {
            return no("shared-copy", format!("texture {i} is not in shared memory"));
        }
        let job = prepare(m, ui, &pics, rec)?;
        let other = match copies.filter(|_| dry && !pics.rings.is_empty()) {
            None => None,
            Some(copies) => {
                let rings = std::mem::take(&mut pics.rings);
                let made = copies().and_then(|bytes| {
                    let ui = Ui { buffers: bytes, ..ui.clone() };
                    let other = prepare_as(&Maker { rings: false, ..*m }, &ui, &pics, rec, true)?;
                    Ok(Other { job: other, copies: ui.buffers, rings })
                });
                match made {
                    Ok(o) => {
                        crate::uisession::say("against-copies", 1);
                        lap("against");
                        Some(o)
                    }
                    Err(why) => {
                        // It may be a kept one, which is waited for.
                        crate::uisession::done(job.snap);
                        return Err(why);
                    }
                }
            }
        };
        turn.wait(TURN_WAIT).map_err(|e| No("shared-fence".into(), e))?;
        submit(&job)?;
        Ok((job, other, target))
    });
    let (mut job, mut other, target) = match made {
        Ok(x) => x,
        Err(why) => return End::NotDrawn(why),
    };
    let tight = |b: &[u8]| b[target.offset as usize..].chunks(4 * target.row as usize).take(ui.height as usize).flat_map(|r| &r[..row]).copied().collect::<Vec<u8>>();
    let unseen = || "the CPU cannot read iOS's memory".to_string();
    // The dry run's own picture: the same words but for the target's memory. And what iOS's image held before, of a pass that loads it.
    let mut before = None;
    let own = if dry {
        before = match ui.load.then(|| cpu.look(target.fd, target.size).ok_or_else(unseen)).transpose() {
            Ok(b) => b.map(|b| tight(&b)),
            Err(why) => return End::NotDrawn(No("shared-look".into(), why)),
        };
        let own = other.as_mut().map_or(&mut job, |o| &mut o.job);
        let r = own.submit(None, None, before.as_deref().map(|b| (b, row)), Some(&|| turn.wait(Duration::ZERO)), rec);
        lap("own");
        match r.and_then(|()| own.picture(ui.width, ui.height).map_err(Step::Fault)) {
            Ok(b) => Some(b),
            Err(Step::Refuse(why)) => return End::NotDrawn(No("shared-job".into(), why)),
            Err(Step::Fault(why)) => return End::Over(why),
        }
    } else {
        None
    };
    let at = if instead { marks(&target) } else { vec![] };
    let (sent, loaded) = (std::cell::Cell::new(false), std::cell::RefCell::new(None));
    let ask = || {
        turn.wait(Duration::ZERO)?;
        if instead && !ui.load {
            // Vulkan's pass clears: it covers them if ours does not come.
            if !cpu.mark(target.fd, target.size, &at) {
                return Err("the CPU cannot write iOS's memory".into());
            }
            turn.wait(Duration::ZERO)?;
        } else if instead {
            loaded.replace(Some(cpu.words(target.fd, target.size, &at).ok_or_else(unseen)?));
            turn.wait(Duration::ZERO)?;
        }
        sent.set(true);
        Ok(())
    };
    let mut bytes = Bytes { before: other.as_ref().map_or_else(Apart::default, Other::apart), ..Bytes::default() };
    let r = job.submit(Some(target.fd), None, None, Some(&ask), rec);
    lap("job");
    if let Some(o) = &other {
        bytes.after = o.apart();
        lap("against-after");
    }
    let end = match r {
        Err(why) => {
            // What was never sent has written nothing.
            if sent.get() {
                held.1 = TurnEnd::Broken;
            }
            match why { Step::Refuse(why) => End::NotDrawn(No("shared-job".into(), why)), Step::Fault(why) => End::Over(why) }
        }
        // Over Vulkan's picture, which stands if our job was dropped.
        Ok(()) if !instead => {
            held.1 = TurnEnd::Drawn;
            End::Drawn
        }
        // The job is over: whatever it left, Vulkan may draw at once.
        Ok(()) => {
            let now = cpu.words(target.fd, target.size, &at);
            // Marks that are left, or places that changed.
            let n = now.as_ref().map(|now| match loaded.borrow().as_ref() {
                Some(before) => now.iter().zip(before).filter(|(a, b)| a != b).count(),
                None => now.iter().filter(|w| **w == MARK).count(),
            });
            crate::uisession::say("looked-at", at.len() as u64);
            crate::uisession::say(if ui.load { "changed" } else { "marks-left" }, n.map_or(u64::MAX, |n| n as u64));
            let after = if dry { cpu.look(target.fd, target.size) } else { None };
            lap("look");
            match (n, after, own) {
                (None, ..) | (_, None, Some(_)) => End::Over(unseen()),
                (Some(n), ..) if n > 0 && !ui.load => End::Over(format!("{n} of {} marks are left in iOS's image: the GPU signalled and did not draw", at.len())),
                // A dry one is looked at whole: that tells a dropped job from a change that lies between the places.
                (Some(0), ..) if ui.load && !dry => End::NotDrawn(No(UNCHANGED.into(), "the GPU signalled, and nothing of iOS's image changed".into())),
                (_, Some(b), Some(own)) => {
                    let seen = tight(&b);
                    let (d, loaded) = (difference(&own, &seen, ui.width), before.as_ref().map(|b| Loaded::of(b, &own, &seen, 4)));
                    match &other {
                        None => End::Dry(d, loaded),
                        Some(o) => {
                            if let Some(Ok(now)) = copies.map(|c| c()) {
                                o.copies.iter().zip(&now).enumerate().filter(|(i, _)| o.rings.contains_key(i)).for_each(|(i, (was, now))| bytes.copy.add(i, now, was));
                            }
                            bytes.flat = own.chunks_exact(4).all(|p| p == &own[..4]);
                            End::Against(d, loaded, bytes)
                        }
                    }
                }
                _ => {
                    held.1 = TurnEnd::Drawn;
                    End::Drawn
                }
            }
        }
    };
    drop(held);
    // Vulkan goes on; the rest is ours alone.
    crate::turn::lap("ends");
    crate::uisession::mark_end();
    job.kicker.exec.ui_look_due();
    if let Some(o) = other { crate::uisession::done(o.job.snap) }
    crate::uisession::done(job.snap);
    end
}

/// The plan's buffers out of iDroid's copy, now ([`into_against`]).
pub type Copies<'a> = &'a dyn Fn() -> Result<Vec<Arc<Vec<u8>>>, No>;

/// The job of copies that one in place is held against, what it was made of, and where the other reads.
struct Other {
    job: Prepared,
    copies: Vec<Arc<Vec<u8>>>,
    rings: BTreeMap<usize, crate::uirings::Ring>,
}

impl Other {
    /// What the CPU finds in place now, beside the copies. Whole buffers, though a draw may read only part of one: which part is not known.
    fn apart(&self) -> Apart {
        let mut a = Apart::default();
        for (&i, r) in &self.rings { a.add(i, &r.read(0, r.len).unwrap_or_default(), &self.copies[i]) }
        a
    }
}

/// [`into_against`] without copies.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn into(m: &Maker, rec: &Arc<PassRecord>, plan: &Plan, ui: &Ui, equal: bool, turn: Option<&dyn Turn>, cpu: &dyn Cpu, dry: bool, submit: &mut dyn FnMut(&Prepared) -> Result<(), No>) -> End {
    into_against(m, rec, plan, ui, equal, turn, cpu, dry, submit, None)
}

/// A buffer that another driver made for one picture of ours (iDroid's `RecLanding`): its rows are as long as those of our own target, whatever the pass's size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Buffer {
    pub fd: i32,
    pub offset: u64,
    /// The whole memory's bytes.
    pub size: u64,
    pub bytes_per_row: u64,
    pub rows: u32,
    /// It holds what the pass loads, as large as the pass.
    pub loaded: bool,
}

impl Buffer {
    /// The buffer as the target of a pass of `size`, where one drawn by copies has `desc`. Two kinds of rows are taken, and `bytes_per_row` says which: `desc`'s, with the pass in the corner of a full
    /// target; or the pass's own, its width rounded up to 128 bytes as an AHardwareBuffer has it, where these are shorter, and then the target is as large as the pass and the job the one of [`into`] for an image of that
    /// size (SHARED-TARGETS.md, 13). That such a size was captured is not asked: a landing is dry until it was equal.
    /// Nothing in the job's words says otherwise than its own target would: the length alone is the buffer's, and what else the job has is held clear of it.
    /// (Android's Vulkan makes exported memory longer than asked, in steps of 64 KiB as far as seen: land2, 0x530000 for 0x52e000.)
    fn target(&self, desc: &Desc, size: (u32, u32)) -> Result<Desc, No> {
        let (bpp, full) = (desc.target.bytes_per_pixel(), desc.target.bytes_per_pixel() * desc.row_pixels() as u64);
        let own = (size.0 as u64 * bpp).next_multiple_of(128);
        let mut d = if self.bytes_per_row == own && own < full {
            let mut d = Desc::with_rows(Target { width: size.0, height: size.1, ..desc.target }, (own / bpp) as u32);
            (d.layout.image, d.force) = (desc.layout.image, true);
            d
        } else {
            desc.clone()
        };
        let (row, h) = (bpp * d.row_pixels() as u64, d.target.height);
        if self.offset != 0 {
            return no("landing-offset", format!("a buffer {:#x} bytes into its memory", self.offset));
        }
        if self.bytes_per_row != row {
            return no("landing-row", format!("rows of {} bytes, our target's have {full}, the pass's own {own}", self.bytes_per_row));
        }
        // The kernel maps a dma-buf whole or not at all, and an import of another length than the memory has ends every submit: `size` is what the memory has. At most what is mapped there
        // for our own largest target.
        if self.rows < h || self.size < row * h as u64 || self.size % 0x1000 != 0 || self.size > uipass::ROOM as u64 {
            return no("landing-length", format!("{} rows and {:#x} bytes for {h} rows of {row}, at most {:#x}", self.rows, self.size, uipass::ROOM));
        }
        if self.fd < 0 {
            return no("shared-fd", format!("descriptor {}", self.fd));
        }
        d.layout.image_size = self.size;
        Ok(d)
    }

    /// The first `h` rows of `row` bytes.
    fn rows(&self, b: &[u8], row: usize, h: u32) -> Vec<u8> {
        b.chunks(self.bytes_per_row as usize).take(h as usize).flat_map(|r| &r[..row]).copied().collect()
    }
}

/// What [`land`] left.
#[derive(Debug, PartialEq)]
pub enum Landed {
    /// Nothing was submitted.
    NotDrawn(No),
    /// Our picture as the buffer holds it, and what the pass had loaded. Nobody compared it yet.
    Drawn { ours: Vec<u8>, before: Option<Vec<u8>> },
    /// Submitted, and no picture: nothing more is submitted in this process.
    Over(String),
}

/// Draws `make`'s pass into a landing buffer while Vulkan waits, for a target that is Vulkan's alone. Dry: the turn always ends `Untouched`, right after our fence, and Vulkan draws the
/// pass. Nothing of iOS's is written, so the CPU leaves no marks there; the buffer holds [`UNWRITTEN`](crate::iosgpu::UNWRITTEN) before the job, or what the pass loads.
#[allow(clippy::too_many_arguments)]
pub fn land(m: &Maker, rec: &Arc<PassRecord>, plan: &Plan, make: &mut dyn FnMut() -> Result<Ui, No>, at: &Buffer, landing: &Landing, turn: &dyn Turn, cpu: &dyn Cpu,
    submit: &mut dyn FnMut(&Prepared) -> Result<(), No>) -> Landed {
    let mut held = Held(turn, TurnEnd::Untouched);
    let made = (|| {
        if plan.load != at.loaded {
            return no("landing-load", if plan.load { "the pass loads, and nothing of it is in the buffer" } else { "the buffer holds something, and the pass clears" });
        }
        if let Some((w, h)) = plan.part {
            return no("turn-part", format!("renders {w}x{h} of its target"));
        }
        let kicker = m.kicker.beside(at.target(&m.kicker.desc, (plan.width, plan.height))?);
        let m = &Maker { kicker: &kicker, base: m.base, pipes: m.pipes, reload: m.reload, rings: false };
        // Before Vulkan waits: the buffer is nobody else's.
        if !at.loaded && !cpu.fill(at.fd, at.size, crate::iosgpu::UNWRITTEN) {
            return no("landing-look", "the CPU cannot write the buffer");
        }
        turn.wait(TURN_WAIT).map_err(|e| No("shared-fence".into(), e))?;
        // Not before the turn: a source copied ahead in it is ready only now, and `make` leaves out the texels of every one that is mapped here (land68: 0 bytes, 560 times).
        let pics = pictures(rec, plan)?;
        let mut ui = make()?;
        // Contents nobody defined may be anything, so they are cleared to zero, with the words of any pass that clears. Then nothing of what the buffer held shows through, whatever the
        // draws leave out. (By copies such a pass is cleared to a mark instead, which must not come into a picture that is to be used.)
        if ui.undefined { (ui.undefined, ui.clear) = (false, [0; 2]) }
        if ui.pipes.iter().any(|p| p.vert.is_some()) {
            return no("shared-vert", "a vertex program of ours draws beside Vulkan's picture only");
        }
        if let Some(i) = (0..plan.textures.len()).find(|i| !pics.textures.contains_key(i) && rec.textures[&plan.textures[*i].0].late.is_none()) {
            return no("shared-copy", format!("texture {i} is not in shared memory"));
        }
        // The job is the one of a pass by copies: our own target's words, whose memory is the buffer.
        let job = prepare(m, &ui, &Pictures { target: no("shared-none", "it lands"), ..pics }, rec)?;
        if job.desc.layout.image_size != at.size {
            return no("landing-length", format!("the job was laid for a target of {:#x} bytes, the buffer has {:#x}", job.desc.layout.image_size, at.size));
        }
        let row = (job.desc.target.bytes_per_pixel() * ui.width as u64) as usize;
        let read = || cpu.look(at.fd, at.size).map(|b| at.rows(&b, row, ui.height));
        let before = match at.loaded {
            true => Some(read().ok_or_else(|| No("landing-look".into(), "the CPU cannot read the buffer".into()))?),
            false => None,
        };
        submit(&job)?;
        Ok((job, before, row, ui.height))
    })();
    let (mut job, before, row, h) = match made {
        Ok(x) => x,
        Err(why) => return Landed::NotDrawn(why),
    };
    let r = job.submit(None, Some(landing), None, Some(&|| turn.wait(Duration::ZERO)), rec);
    lap("job");
    // Nothing of iOS's holds our picture, so Vulkan goes on whatever became of it. But a job that never ended may still read iOS's.
    if matches!(r, Err(Step::Fault(_))) { held.1 = TurnEnd::Broken }
    drop(held);
    lap("ends");
    match r {
        Ok(()) => {}
        Err(Step::Refuse(why)) => return Landed::NotDrawn(No("shared-job".into(), why)),
        Err(Step::Fault(why)) => return Landed::Over(why),
    }
    crate::uisession::mark_end();
    let ours = cpu.look(at.fd, at.size).map(|b| at.rows(&b, row, h));
    lap("look");
    job.kicker.exec.ui_look_due();
    crate::uisession::done(std::mem::take(&mut job.snap));
    match ours {
        Some(ours) => Landed::Drawn { ours, before },
        None => Landed::Over("the CPU cannot read the landing buffer".into()),
    }
}

/// `f` on the CPU's map of a whole dma-buf, between the kernel's begin and end of CPU access. None: it cannot be mapped, or the kernel refused.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn mapped<R>(fd: i32, size: u64, write: bool, f: impl FnOnce(*mut u8, usize) -> R) -> Option<R> {
    use std::ffi::c_void;
    unsafe extern "C" {
        fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut c_void;
        fn munmap(addr: *mut c_void, len: usize) -> i32;
        fn ioctl(fd: i32, request: std::ffi::c_ulong, ...) -> i32;
    }
    // linux/dma-buf.h: DMA_BUF_IOCTL_SYNC, `_IOW('b', 0, struct dma_buf_sync)`; READ 1, WRITE 2, START 0, END 4.
    const SYNC: std::ffi::c_ulong = 0x4008_6200;
    let how = if write { 3u64 } else { 1 };
    let sync = |flags: u64| {
        // SAFETY: the kernel reads the 8 bytes.
        unsafe { ioctl(fd, SYNC, &flags as *const u64) == 0 }
    };
    let n = usize::try_from(size).ok()?;
    // SAFETY: a new mapping, MAP_SHARED, of a descriptor the caller's record keeps open.
    let p = unsafe { mmap(std::ptr::null_mut(), n, how as i32, 1, fd, 0) };
    if p == !0usize as *mut c_void {
        return None;
    }
    let mut out = None;
    if sync(how) {
        let r = f(p as *mut u8, n);
        out = sync(how | 4).then_some(r);
    }
    // SAFETY: the mapping made above.
    unsafe { munmap(p, n) };
    out
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn mapped<R>(_: i32, _: u64, _: bool, _: impl FnOnce(*mut u8, usize) -> R) -> Option<R> {
    None
}

/// [`Look`] on the phone.
pub fn look(fd: i32, size: u64) -> Option<Vec<u8>> {
    mapped(fd, size, false, |p, n| {
        let mut v = vec![0u8; n];
        // SAFETY: `n` mapped bytes; the GPU may write them meanwhile, which a byte copy takes as it finds.
        unsafe { std::ptr::copy_nonoverlapping(p as *const u8, v.as_mut_ptr(), n) };
        v
    })
}

/// [`Cpu`] on the phone.
pub struct Phone;

impl Cpu for Phone {
    fn look(&self, fd: i32, size: u64) -> Option<Vec<u8>> {
        look(fd, size)
    }
    fn mark(&self, fd: i32, size: u64, at: &[u64]) -> bool {
        at.iter().all(|a| a + 4 <= size && a % 4 == 0) && mapped(fd, size, true, |p, _| {
            // SAFETY: words inside the mapping.
            at.iter().for_each(|&a| unsafe { (p.add(a as usize) as *mut u32).write_volatile(u32::from_le_bytes(MARK)) })
        }).is_some()
    }
    fn fill(&self, fd: i32, size: u64, byte: u8) -> bool {
        // SAFETY: `n` mapped bytes, ours to write: the caller's word.
        mapped(fd, size, true, |p, n| unsafe { std::ptr::write_bytes(p, byte, n) }).is_some()
    }
    fn words(&self, fd: i32, size: u64, at: &[u64]) -> Option<Vec<[u8; 4]>> {
        if !at.iter().all(|a| a + 4 <= size && a % 4 == 0) {
            return None;
        }
        // SAFETY: words inside the mapping.
        mapped(fd, size, false, |p, _| at.iter().map(|&a| unsafe { (p.add(a as usize) as *const u32).read_volatile() }.to_le_bytes()).collect())
    }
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
        /// If given: a fence is open until it was waited for (its descriptor is here then), and each submit says in `behind` whether the kernel was told of another's.
        pub(crate) open: Option<std::collections::HashSet<i32>>,
        pub(crate) behind: Vec<bool>,
        /// How many fences were merged into another, for a job that waits for more than one.
        pub(crate) merged: u32,
        /// Bytes of dma-bufs that a test learned of only later.
        pub(crate) sizes: HashMap<i32, u64>,
        /// Descriptor whose mapping was taken down, and what had happened last in `order`.
        gone: Vec<(i32, String)>,
    }
    pub(crate) type Seen = Arc<Mutex<Log>>;

    /// smelt-kmd's `Recorder` with dma-bufs of known sizes; one without a size is refused.
    /// The last two: the descriptor behind a PMR, and behind a mapping.
    struct Kernel(Recorder, HashMap<i32, u64>, Seen, RefCell<HashMap<u64, i32>>, RefCell<HashMap<u64, i32>>);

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
                    let size = log.sizes.get(&fd).or(self.1.get(&fd)).copied().ok_or(22)?;
                    self.0.bridge(call, input, output)?;
                    output[8..16].copy_from_slice(&size.to_le_bytes());
                    self.3.borrow_mut().insert(u64::from_le_bytes(output[16..24].try_into().unwrap()), fd);
                    return Ok(());
                }
                (6, 16) => if let Some(&fd) = self.3.borrow().get(&u64_at(offset_of!(InMap, pmr))) {
                    log.imported.push((fd, u64_at(offset_of!(InMap, addr)), u64_at(offset_of!(InMap, len))));
                    self.0.bridge(call, input, output)?;
                    self.4.borrow_mut().insert(u64::from_le_bytes(output[..8].try_into().unwrap()), fd);
                    return Ok(());
                },
                (6, 17) => if let Some(fd) = self.4.borrow_mut().remove(&u64_at(0)) {
                    let last = log.order.last().cloned().unwrap_or_default();
                    log.gone.push((fd, last));
                },
                (130, 10) => {
                    let cmd = |p, n| {
                        // SAFETY: the caller's command bytes, alive during the call.
                        let b = unsafe { std::slice::from_raw_parts(u64_at(p) as *const u8, i32_at(n) as usize) };
                        b.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()
                    };
                    log.kicks.push((cmd(offset_of!(InRender, cmd_ta), offset_of!(InRender, size_ta)), cmd(offset_of!(InRender, cmd_3d), offset_of!(InRender, size_3d))));
                    log.order.push("kick".into());
                    // Its fence has the number of every other here, and is open until somebody waits.
                    if let Some(open) = &mut log.open { open.clear() }
                    log.behind.push(i32_at(offset_of!(InRender, check_ta)) != -1);
                    assert_eq!(i32_at(offset_of!(InRender, check_3d)), -1, "a 3D alone waits for nobody");
                }
                _ => {}
            }
            self.0.bridge(call, input, output)
        }
        fn map(&self, pmr: u64, size: usize) -> Result<*mut u8, i32> { self.0.map(pmr, size) }
        // SAFETY: the caller's contract.
        unsafe fn unmap(&self, ptr: *mut u8, size: usize) { unsafe { self.0.unmap(ptr, size) } }
        fn open_timeline(&self, name: &[u8; 32]) -> Result<i32, i32> { self.0.open_timeline(name) }
        fn poll(&self, fd: i32, timeout_ms: i32) -> Result<bool, i32> {
            let r = self.0.poll(fd, timeout_ms);
            if let (Some(open), Ok(true)) = (&mut self.2.lock().unwrap().open, &r) { open.insert(fd); }
            r
        }
        fn status(&self, fd: i32) -> Option<i32> { self.2.lock().unwrap().open.as_ref().map(|o| o.contains(&fd) as i32) }
        /// As the kernel's: a new file, the caller's to close.
        fn merge(&self, _: i32, _: i32) -> Result<i32, i32> { self.2.lock().unwrap().merged += 1; Ok(MERGED_FD) }
        fn close(&self, fd: i32) { if fd != MERGED_FD { self.0.close(fd) } }
    }
    const MERGED_FD: i32 = 9000;

    /// A kicker on a fake kernel that knows these dma-bufs; `hangs`: no fence ever signals.
    pub(crate) fn kicker(dir: &std::path::Path, base: &IosBase, sizes: &[(i32, u64)], hangs: bool) -> (ReplayKicker, Seen) {
        let (seen, sizes): (Seen, HashMap<_, _>) = (Seen::default(), sizes.iter().copied().collect());
        let s = seen.clone();
        let region = crate::uipass::tests::zeroed(ROOM as usize);
        let mut exec = PvrExecutor::new(Box::new(move || {
            s.lock().unwrap().opened += 1;
            let r = Recorder::new(false);
            Ok(Box::new(Kernel(if hangs { r.unsignalled() } else { r }, sizes.clone(), s.clone(), Default::default(), Default::default())))
        }), dir.into(), Default::default(), region);
        (exec.hang_us, exec.total_us) = (u64::MAX, u64::MAX);
        let mut desc = Desc::new(Target { width: 780, height: 1740, tiling: Tiling::Linear, format: Format::Bgra8 });
        desc.layout.image = ReplayKicker::target_va_for(base);
        (ReplayKicker::new(Arc::new(exec), desc, Default::default(), base).unwrap(), seen)
    }

    pub(crate) fn picture(id: u64, fd: i32, format: i32, width: u32, height: u32, row: u32, bpp: u64) -> SharedPicture {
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
        Some(Case { dir, base, pipes, rec, pipe, reload: Reload([((BGRA8, 0), vec![1; 19]), ((uipass::RGBA16F, 0), vec![3; 15])].into()) })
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
            let ui = Ui { depth: None, width: plan.width, height: plan.height, format: BGRA8, load: plan.load, undefined: plan.undefined, clear: plan.clear, pipes: vec![self.pipe.clone(); plan.pipelines.len()], draws: plan.draws.clone(),
                buffers: plan.buffers.iter().map(|b| Arc::new(rec.buffers[b].bytes().unwrap())).collect(), textures, samplers };
            (rec, plan, ui)
        }
        pub(crate) fn maker<'a>(&'a self, kicker: &'a ReplayKicker) -> Maker<'a> {
            Maker { kicker, base: &self.base, pipes: &self.pipes, reload: Some(&self.reload), rings: false }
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
        let mut go = |theirs: &[u8], look: &Look<'_>| beside(&c.maker(&k), &rec, &plan, &ui, theirs, None, look, &mut |_, _| { asked += 1; Ok(()) }, None, &mut || done += 1);
        assert_eq!(go(&theirs, &look), End::Compared(difference(&theirs, &theirs, 100), Sources::Same, None));
        {
            let log = seen.lock().unwrap();
            assert_eq!(log.imported, [(SOURCE_FD, GUEST_WINDOW.0, 0x2000)], "the source alone; the target is ours");
            assert_eq!((log.kicks.len(), log.kicks[0].0[0x84 / 4], log.kicks[0].1[0x10c / 4]), (1, 39 << 16 | 103, 127));
        }
        // A pixel of the last row, which lies behind the longer rows.
        let mut other = theirs.clone();
        other[(35 * 100 + 99) * 4] = 0;
        let End::Compared(d, Sources::Unknown, _) = go(&other, &|_, _| None) else { panic!() };
        assert_eq!((d.pixels, d.first), (1, Some((99, 35))));
        // Written over since: no submit.
        now.borrow_mut()[7] ^= 1;
        assert!(matches!(go(&theirs, &look), End::NotDrawn(No(w, _)) if w == "shared-moved"));
        assert_eq!((asked, done, seen.lock().unwrap().kicks.len()), (2, 2, 2), "the end of each job is told, and of nothing else");
        assert_eq!(beside(&c.maker(&k), &rec, &plan, &ui, &theirs, None, &|_, _| None, &mut |_, _| no("shared-over", ""), None, &mut || panic!()), End::NotDrawn(No("shared-over".into(), "".into())));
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
            let go = || beside(&c.maker(&k), &rec, &plan, &ui, &theirs, None, &|_, _| None, &mut |_, _| Ok(()), None, &mut || ());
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
        if crate::uisession::slim() { return println!("SKIP: it checks the whole job; a slim one and its slot: uisession's a_slot_keeps_the_pictures_its_jobs_name") }
        let Some(c) = case(100, 36, 128) else { return };
        let (rec, plan, ui) = c.made();
        let (mut k, seen) = kicker(&c.dir, &c.base, &c.sizes(), false);
        let p = prepare(&c.maker(&k), &ui, &pictures(&rec, &plan).unwrap(), &rec).unwrap();
        let bad = vec![(0x80_1100_0000, p.textures[0].1.clone())];
        assert!(matches!(k.kick_beside(&p.desc, &p.snap, p.ta.clone(), &bad, &[], None, None, None, None), Err(Step::Refuse(w)) if w.contains("lies under a texture")));
        assert_eq!((seen.lock().unwrap().opened, k.exec.hung()), (0, false));
        // The check says so too, and holds each entry to its picture.
        let mut out = Outside { own_size: true, textures: [(0, Span { va: GUEST_WINDOW.0, size: 0x2000, row: 48, placed: false })].into(), ..Outside::default() };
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

    /// The CPU's hands on a target that a fake GPU draws into, or does not.
    #[derive(Default)]
    pub(crate) struct Hands {
        pub(crate) seen: Option<Seen>,
        /// Marks a job leaves; the marks cannot be put.
        pub(crate) left: usize,
        pub(crate) no_marks: bool,
        /// What the target holds at each look: the last stays.
        pub(crate) looks: RefCell<Vec<u8>>,
    }
    /// Everything of ours arrives.
    pub(crate) const CPU: Hands = Hands { seen: None, left: 0, no_marks: false, looks: RefCell::new(Vec::new()) };
    impl Hands {
        /// Another picture each time, if none is given.
        fn next(&self) -> u8 {
            static N: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
            let mut looks = self.looks.borrow_mut();
            if looks.len() > 1 { looks.remove(0) } else { looks.first().copied().unwrap_or_else(|| N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) }
        }
        fn say(&self, what: &str) {
            if let Some(s) = &self.seen { s.lock().unwrap().order.push(what.into()) }
        }
    }
    impl Cpu for Hands {
        fn look(&self, _: i32, size: u64) -> Option<Vec<u8>> {
            self.say("look");
            Some(vec![self.next(); size as usize])
        }
        fn mark(&self, _: i32, size: u64, at: &[u64]) -> bool {
            assert!(at.iter().all(|a| a + 4 <= size));
            self.say("mark");
            !self.no_marks
        }
        fn fill(&self, _: i32, _: u64, _: u8) -> bool {
            self.say("fill");
            !self.no_marks
        }
        fn words(&self, _: i32, _: u64, at: &[u64]) -> Option<Vec<[u8; 4]>> {
            self.say("words");
            let mut v = vec![[self.next(); 4]; at.len()];
            v[..self.left].fill(MARK);
            Some(v)
        }
    }

    /// The marks reach every tile of a target and its last column and row.
    #[test]
    fn marks_lie_in_every_tile() {
        for (w, h, row) in [(780, 1740, 800u32), (100, 36, 128), (17, 9, 32), (16, 8, 32)] {
            let p = Picture::of(&shared_texture(w, h, row)).unwrap().unwrap();
            let at = marks(&p);
            let set: std::collections::BTreeSet<_> = at.iter().map(|a| ((a / 4) % row as u64, (a / 4) / row as u64)).collect();
            assert_eq!(set.len(), at.len(), "each once");
            assert!(set.iter().all(|&(x, y)| x < w as u64 && y < h as u64));
            assert!(set.contains(&(w as u64 - 1, h as u64 - 1)));
            for (x, y) in (0..w.div_ceil(16)).flat_map(|x| (0..h.div_ceil(16)).map(move |y| (x as u64, y as u64))) {
                assert!(set.iter().any(|m| (m.0 / 16, m.1 / 16) == (x, y)), "{w}x{h}: tile {x} {y}");
            }
        }
    }

    fn shared_texture(w: u32, h: u32, row: u32) -> RecTexture {
        let mut t = RecTexture::default();
        (t.width, t.height, t.pixel_format, t.shared) = (w as u64, h as u64, 80, Some(picture(100, TARGET_FD, 44, w, h, row, 4)));
        t
    }

    /// In Vulkan's stead a signalled fence is no proof (all3, submit 147): what the CPU sees in iOS's image is. Marks that are left, or a target
    /// that did not change, and Vulkan draws the pass, at once.
    #[test]
    fn a_job_that_drew_nothing_leaves_the_pass_to_vulkan() {
        let Some(mut c) = case(100, 36, 128) else { return };
        let class = |e: End| match e { End::NotDrawn(n) => n.0, e => format!("{e:?}") };
        for load in [false, true] {
            if load { c.load() }
            let (rec, plan, ui) = c.made();
            let (k, seen) = kicker(&c.dir, &c.base, &c.sizes(), false);
            let go = |cpu: Hands, gives: Result<(), String>| {
                seen.lock().unwrap().order.clear();
                let t = Fake { drew: false, gives, seen: seen.clone(), ends: Default::default() };
                let end = into(&c.maker(&k), &rec, &plan, &ui, true, Some(&t), &Hands { seen: Some(seen.clone()), ..cpu }, false, &mut |_| Ok(()));
                let order = std::mem::take(&mut seen.lock().unwrap().order);
                (end, order.join(" "), t.ends.take())
            };
            let (end, order, ends) = go(Hands::default(), Ok(()));
            assert_eq!((end, ends), (End::Drawn, vec![TurnEnd::Drawn]));
            // A session brings the sources first, then the target.
            let imports = if crate::uisession::on() { "import 40 import 30" } else { "import 30 import 40" };
            assert_eq!(order, format!("wait {imports} wait {} wait kick {} done Drawn", if load { "words" } else { "mark" }, "words"));
            let (end, order, ends) = go(Hands { left: 3, looks: vec![7].into(), ..Hands::default() }, Ok(()));
            assert_eq!(ends, [TurnEnd::Untouched]);
            assert!(order.contains("kick"));
            if load { assert_eq!(class(end), UNCHANGED) } else { assert!(matches!(&end, End::Over(w) if w.contains("3 of")), "{end:?}") }
            assert!(!k.exec.hung(), "the job is over");
            // No marks, no job.
            if !load {
                let (end, order, ends) = go(Hands { no_marks: true, ..Hands::default() }, Ok(()));
                assert_eq!((class(end), ends), ("shared-job".into(), vec![TurnEnd::Untouched]));
                assert!(!order.contains("kick") && !k.exec.hung());
            }
            assert_eq!(go(Hands::default(), Ok(())).0, End::Drawn, "the next one goes");
        }
    }

    /// A turn that runs out while the job's memory is made: nothing is kicked, nothing is over, and the next job goes.
    #[test]
    fn a_job_that_is_late_is_not_kicked() {
        struct Late(Fake, std::cell::Cell<u32>);
        impl Turn for Late {
            fn vulkan_drew(&self) -> bool { self.0.drew }
            fn wait(&self, d: Duration) -> Result<(), String> {
                self.0.wait(d)?;
                self.1.set(self.1.get() - 1);
                if self.1.get() == 0 { Err("too little of the turn is left".into()) } else { Ok(()) }
            }
            fn done(&self, end: TurnEnd) { self.0.done(end) }
        }
        let Some(c) = case(100, 36, 128) else { return };
        let (rec, plan, ui) = c.made();
        let (k, seen) = kicker(&c.dir, &c.base, &c.sizes(), false);
        for n in [2, 3] {
            let t = Late(Fake { drew: false, gives: Ok(()), seen: seen.clone(), ends: Default::default() }, n.into());
            let end = into(&c.maker(&k), &rec, &plan, &ui, true, Some(&t), &CPU, false, &mut |_| Ok(()));
            assert_eq!(end, End::NotDrawn(No("shared-job".into(), "too little of the turn is left".into())));
            assert_eq!(*t.0.ends.borrow(), [TurnEnd::Untouched]);
            assert!(seen.lock().unwrap().kicks.is_empty() && !k.exec.hung());
        }
        let end = beside(&c.maker(&k), &rec, &plan, &ui, &[0x5a; 100 * 36 * 4], None, &|_, _| None, &mut |_, _| Ok(()), Some(&|| Err("late".into())), &mut || panic!());
        assert_eq!(end, End::NotDrawn(No("shared-job".into(), "late".into())));
        let t = Fake { drew: false, gives: Ok(()), seen: seen.clone(), ends: Default::default() };
        assert_eq!(into(&c.maker(&k), &rec, &plan, &ui, true, Some(&t), &CPU, false, &mut |_| Ok(())), End::Drawn);
    }

    /// A pass with a vertex program of ours never gets iOS's image, though its shape is proved: not in Vulkan's stead, not dry, not over Vulkan's picture. Nothing is mapped and nothing is
    /// kicked, and the turn goes back as it came. Beside Vulkan's picture it draws.
    #[test]
    fn our_vertex_program_never_gets_the_guests_image() {
        let Some(mut c) = case(100, 36, 128) else { return };
        if !crate::uivert::tests::put_ours(&mut c.pipes, &mut c.pipe, &c.rec.pipelines[&9]) { return println!("SKIP: no library folder") }
        for load in [false, true] {
            if load { c.load() }
            let (rec, plan, ui) = c.made();
            assert!(ui.pipes.iter().all(|p| p.vert.is_some()));
            let (k, seen) = kicker(&c.dir, &c.base, &c.sizes(), false);
            for (drew, dry) in [(false, false), (false, true), (true, false), (true, true)] {
                let t = Fake { drew, gives: Ok(()), seen: seen.clone(), ends: Default::default() };
                let end = into(&c.maker(&k), &rec, &plan, &ui, true, Some(&t), &CPU, dry, &mut |_| panic!("submitted"));
                assert!(matches!(&end, End::NotDrawn(n) if n.0 == "shared-vert"), "drew {drew}, dry {dry}: {end:?}");
                assert_eq!(*t.ends.borrow(), [TurnEnd::Untouched]);
            }
            let log = seen.lock().unwrap();
            assert!(log.kicks.is_empty() && log.imported.is_empty(), "{:?}", log.order);
        }
    }

    /// Dry: the job goes into memory of ours, then into iOS's image; the CPU compares the two there, and Vulkan draws the pass all the same.
    #[test]
    fn a_dry_job_is_compared_in_the_guests_image_and_drawn_again() {
        let Some(mut c) = case(100, 36, 128) else { return };
        for load in [false, true] {
            if load { c.load() }
            let (rec, plan, ui) = c.made();
            let (k, seen) = kicker(&c.dir, &c.base, &c.sizes(), false);
            // The fake GPU draws nothing: our own memory keeps what was put there: the filling, or what iOS's image held.
            let ours = if load { 7 } else { crate::iosgpu::UNWRITTEN };
            for (holds, pixels) in [(ours, 0), (ours ^ 1, 3600)] {
                seen.lock().unwrap().order.clear();
                let t = Fake { drew: false, gives: Ok(()), seen: seen.clone(), ends: Default::default() };
                let looks = if load { vec![7, 8, 9, holds] } else { vec![holds] };
                let end = into(&c.maker(&k), &rec, &plan, &ui, true, Some(&t), &Hands { looks: looks.into(), ..Hands::default() }, true, &mut |_| Ok(()));
                assert!(matches!(end, End::Dry(d, _) if d.pixels == pixels), "load {load}: {end:?}");
                assert_eq!(*t.ends.borrow(), [TurnEnd::Untouched]);
                let order = seen.lock().unwrap().order.clone();
                assert_eq!(order.iter().filter(|x| *x == "kick").count(), 2);
                assert_eq!(order.iter().position(|x| x == "import 30").map(|i| order[..i].contains(&"kick".into())), Some(true), "ours first");
            }
            let t = Fake { drew: true, gives: Ok(()), seen: seen.clone(), ends: Default::default() };
            let end = into(&c.maker(&k), &rec, &plan, &ui, true, Some(&t), &CPU, true, &mut |_| panic!());
            assert!(matches!(end, End::NotDrawn(n) if n.0 == if load { "shared-load" } else { "shared-dry" }));
        }
    }

    /// A dry job that changed nothing at the places looked at: equal, if its change lies between them; dropped, if iOS's image is as before and our own
    /// memory is not.
    #[test]
    fn a_dry_job_tells_a_small_change_from_a_dropped_one() {
        let Some(mut c) = case(100, 36, 128) else { return };
        c.load();
        let (rec, plan, ui) = c.made();
        let (k, seen) = kicker(&c.dir, &c.base, &c.sizes(), false);
        /// Looks at the places always see the same; the whole image is `before`, then `after`.
        struct Between(RefCell<Vec<Vec<u8>>>);
        impl Cpu for Between {
            fn look(&self, _: i32, _: u64) -> Option<Vec<u8>> { Some(self.0.borrow_mut().remove(0)) }
            fn mark(&self, _: i32, _: u64, _: &[u64]) -> bool { panic!() }
            fn fill(&self, _: i32, _: u64, _: u8) -> bool { panic!() }
            fn words(&self, _: i32, _: u64, at: &[u64]) -> Option<Vec<[u8; 4]>> { Some(vec![[1; 4]; at.len()]) }
        }
        let size = c.sizes()[0].1 as usize;
        let go = |after: Vec<u8>| {
            let t = Fake { drew: false, gives: Ok(()), seen: seen.clone(), ends: Default::default() };
            let end = into(&c.maker(&k), &rec, &plan, &ui, true, Some(&t), &Between(vec![vec![7; size], after].into()), true, &mut |_| Ok(()));
            assert_eq!(*t.ends.borrow(), [TurnEnd::Untouched]);
            end
        };
        // The fake GPU changes nothing in our own memory, either, which holds what was loaded.
        assert!(matches!(go(vec![7; size]), End::Dry(d, Some(Loaded { changed: 0, dropped: false })) if d.pixels == 0));
        let mut one = vec![7; size];
        one[4 * 3] = 8;
        assert!(matches!(go(one), End::Dry(d, Some(_)) if d.pixels == 1));
        assert_eq!(Loaded::of(&[7; 8], &[7, 7, 7, 7, 8, 7, 7, 7], &[7; 8], 4), Loaded { changed: 1, dropped: true });
    }

    /// Of a pass that loads: how much Vulkan changed, and whether ours is what was loaded.
    #[test]
    fn an_equal_picture_says_what_the_pass_changed() {
        let Some(mut c) = case(100, 36, 128) else { return };
        c.load();
        let (rec, plan, ui) = c.made();
        let (k, _) = kicker(&c.dir, &c.base, &c.sizes(), false);
        let n = 100 * 36 * 4;
        let go = |theirs: &[u8]| match beside(&c.maker(&k), &rec, &plan, &ui, theirs, Some(&vec![3; n]), &|_, _| None, &mut |_, _| Ok(()), None, &mut || ()) {
            End::Compared(d, _, l) => (d.pixels, l.unwrap()),
            e => panic!("{e:?}"),
        };
        // The fake GPU draws nothing.
        assert_eq!(go(&vec![3; n]), (0, Loaded { changed: 0, dropped: false }));
        let mut theirs = vec![3; n];
        theirs[..8].fill(4);
        assert_eq!(go(&theirs), (2, Loaded { changed: 2, dropped: true }));
    }

    pub(crate) struct Fake { pub drew: bool, pub gives: Result<(), String>, pub seen: Seen, pub ends: RefCell<Vec<TurnEnd>> }
    impl Turn for Fake {
        fn vulkan_drew(&self) -> bool { self.drew }
        fn wait(&self, _: Duration) -> Result<(), String> { self.seen.lock().unwrap().order.push("wait".into()); self.gives.clone() }
        fn done(&self, end: TurnEnd) { self.seen.lock().unwrap().order.push(format!("done {end:?}")); self.ends.borrow_mut().push(end) }
    }

    /// Into a landing buffer: it is filled before Vulkan is waited for, the job has the buffer as its target and iOS's image nowhere, Vulkan goes on right after the kick with "untouched",
    /// and only then the picture is read. Of BGRA8 and of RGBA16F, whose rows are twice as long. What does not fit is refused by name, and nothing is sent.
    #[test]
    fn a_landing_is_drawn_into_the_buffer_and_nowhere_else() {
        if !crate::uisession::tests::as_on_the_phone("uishared::tests::a_landing_is_drawn_into_the_buffer_and_nowhere_else") { return }
        const BUFFER_FD: i32 = 70;
        for (format, bpp) in [(BGRA8, 4u64), (uipass::RGBA16F, 8)] {
            // As long as our target, and as Android's Vulkan makes it: the job is the same word for word, and the kernel is asked for the memory's whole length.
            let exact = (780 * bpp * 1740).next_multiple_of(0x1000);
            let mut jobs = Vec::new();
            for size in [exact, exact.next_multiple_of(0x10000)] {
            let Some(mut c) = case(100, 36, 128) else { return };
            c.rec.textures.get_mut(&1).unwrap().shared = None;
            c.rec.textures.get_mut(&1).unwrap().pixel_format = format;
            c.rec.pipelines.values_mut().for_each(|p| Arc::make_mut(p).colors[0].1 = format);
            let good = Buffer { fd: BUFFER_FD, offset: 0, size, bytes_per_row: 780 * bpp, rows: 1740, loaded: false };
            let source = c.rec.textures[&3].shared.unwrap();
            for load in [false, true] {
                if load { c.load() }
                let (rec, plan, mut ui) = c.made();
                ui.format = format;
                let (k, seen) = kicker(&c.dir, &c.base, &[(source.fd, source.size), (BUFFER_FD, size)], false);
                let k = k.on((780, 1740), uipass::target_format(format).unwrap());
                let mut m = c.maker(&k);
                let reload = Reload([((BGRA8, 0), vec![1; 19]), ((uipass::RGBA16F, 0), vec![3; 15])].into());
                m.reload = Some(&reload);
                let laid = RefCell::new(Vec::new());
                let go = |at: Buffer, cpu: Hands, gives: Result<(), String>| {
                    let mut buffer = crate::uisession::LandingBuffer::made(BUFFER_FD, Arc::new(()));
                    let landing = buffer.next().unwrap();
                    seen.lock().unwrap().order.clear();
                    let t = Fake { drew: false, gives, seen: seen.clone(), ends: Default::default() };
                    let end = land(&m, &rec, &plan, &mut || Ok(ui.clone()), &at, &landing, &t, &Hands { seen: Some(seen.clone()), ..cpu }, &mut |p| { laid.borrow_mut().push((load, p.snap.bufs.clone(), p.snap.parts.clone(), p.ta.clone())); Ok(()) });
                    assert_eq!(t.ends.take(), [TurnEnd::Untouched]);
                    drop(landing);
                    (end, std::mem::take(&mut seen.lock().unwrap().order).join(" "), buffer.next().is_some())
                };
                let at = Buffer { loaded: load, ..good };
                let (end, order, free) = go(at, Hands { looks: vec![1, 2].into(), ..Hands::default() }, Ok(()));
                let picture = |b: u8| vec![b; (100 * bpp * 36) as usize];
                let want = if load { Landed::Drawn { ours: picture(2), before: Some(picture(1)) } } else { Landed::Drawn { ours: picture(1), before: None } };
                assert!(end == want, "{format} {load}: {:?}", if let Landed::Drawn { .. } = end { "another picture".into() } else { format!("{end:?}") });
                let first = if load { "wait look" } else { "fill wait" };
                assert_eq!(order, format!("{first} import {} import {BUFFER_FD} wait kick done Untouched look", source.fd), "{format} {load}");
                assert!(free, "the job is over and nobody reads the picture: the buffer may be drawn into again");
                let why = |x: (Landed, String, bool)| { assert!(!x.1.contains("kick"), "{}", x.1); match x.0 { Landed::NotDrawn(n) => n.0, e => format!("{e:?}") } };
                assert_eq!(why(go(Buffer { bytes_per_row: at.bytes_per_row + 64, ..at }, Hands::default(), Ok(()))), "landing-row");
                assert_eq!(why(go(Buffer { offset: 0x1000, ..at }, Hands::default(), Ok(()))), "landing-offset");
                assert_eq!(why(go(Buffer { rows: 1739, ..at }, Hands::default(), Ok(()))), "landing-length");
                for wrong in [exact - 0x1000, size + 0x800, uipass::ROOM as u64 + 0x1000] { assert_eq!(why(go(Buffer { size: wrong, ..at }, Hands::default(), Ok(()))), "landing-length", "{wrong:#x}") }
                assert!(seen.lock().unwrap().imported.contains(&(BUFFER_FD, RELOCATED_TARGET_VA, size)), "mapped whole: {:x?}", seen.lock().unwrap().imported);
                jobs.extend(laid.take().into_iter().take(1));
                assert_eq!(why(go(Buffer { loaded: !load, ..at }, Hands::default(), Ok(()))), "landing-load");
                assert_eq!(why(go(at, Hands::default(), Err("too late".into()))), "shared-fence");
                if !load { assert_eq!(why(go(at, Hands { no_marks: true, ..Hands::default() }, Ok(()))), "landing-look") }
                println!("KIND landing format {format} load {load}, {size:#x} bytes: {order}");
            }
            }
            let (short, long) = jobs.split_at(2);
            assert!(long.len() == 2 && short == long, "{format}: a longer buffer makes another job");
        }
    }

    /// A pass that neither loads nor clears (iOS's 126x126, in every run) lands as one that clears to zero: the same job word for word. And of what the buffer held before nothing is left, here
    /// on a GPU that draws nothing at all.
    #[test]
    fn a_landing_of_undefined_contents_is_a_clear() {
        if !crate::uisession::tests::as_on_the_phone("uishared::tests::a_landing_of_undefined_contents_is_a_clear") { return }
        struct Memory(RefCell<Vec<u8>>);
        impl Cpu for Memory {
            fn look(&self, _: i32, size: u64) -> Option<Vec<u8>> { Some(self.0.borrow()[..size as usize].to_vec()) }
            fn mark(&self, _: i32, _: u64, _: &[u64]) -> bool { panic!() }
            fn fill(&self, _: i32, size: u64, byte: u8) -> bool { self.0.borrow_mut()[..size as usize].fill(byte); true }
            fn words(&self, _: i32, _: u64, _: &[u64]) -> Option<Vec<[u8; 4]>> { panic!() }
        }
        const OLD: u8 = 0x77;
        for (format, bpp, w, h) in [(BGRA8, 4u64, 126, 126), (BGRA8, 4, 164, 164), (uipass::RGBA16F, 8, 98, 98)] {
            let size = (780 * bpp * 1740).next_multiple_of(0x10000);
            let mut jobs = Vec::new();
            for load in [0, 2] {
                let Some(mut c) = case(w, h, w.next_multiple_of(32)) else { return };
                c.rec.textures.get_mut(&1).unwrap().shared = None;
                c.rec.textures.get_mut(&1).unwrap().pixel_format = format;
                c.rec.pipelines.values_mut().for_each(|p| Arc::make_mut(p).colors[0].1 = format);
                c.rec.colors[0].load = load;
                let source = c.rec.textures[&3].shared.unwrap();
                let (rec, plan, mut ui) = c.made();
                ui.format = format;
                assert_eq!((plan.undefined, plan.load, plan.clear), (load == 0, false, [0; 2]));
                let (k, seen) = kicker(&c.dir, &c.base, &[(source.fd, source.size), (70, size)], false);
                let k = k.on((780, 1740), uipass::target_format(format).unwrap());
                let mut buffer = crate::uisession::LandingBuffer::made(70, Arc::new(()));
                let landing = buffer.next().unwrap();
                let at = Buffer { fd: 70, offset: 0, size, bytes_per_row: 780 * bpp, rows: 1740, loaded: false };
                let memory = Memory(vec![OLD; size as usize].into());
                let t = Fake { drew: false, gives: Ok(()), seen: seen.clone(), ends: Default::default() };
                let end = land(&c.maker(&k), &rec, &plan, &mut || Ok(ui.clone()), &at, &landing, &t, &memory, &mut |p| { jobs.push((p.snap.bufs.clone(), p.snap.parts.clone(), p.ta.clone())); Ok(()) });
                let Landed::Drawn { ours, before: None } = end else { panic!("{format} {w}x{h} load {load}: {end:?}") };
                assert!(ours.len() as u64 == w as u64 * h as u64 * bpp && ours.iter().all(|&b| b == crate::iosgpu::UNWRITTEN) && !memory.0.borrow().contains(&OLD), "{format} {w}x{h}: something old is left");
            }
            assert!(jobs.len() == 2 && jobs[0] == jobs[1], "{format} {w}x{h}: not the job of a clear");
            println!("KIND landing format {format} {w}x{h}, undefined contents: the job of a clear");
        }
    }

    /// A source that iDroid copies ahead in the turn itself (iOS's 68x72, `SMELT_SHARED_FRESH=1`) is there only once the turn has come: until then it is recorded and not ready. The job names the
    /// page of just this copy, also where an older one lies in the same memory; what cannot be mapped is read. A copy that failed, or never came, refuses the landing, and nothing is sent.
    #[test]
    fn a_landing_takes_a_source_that_is_copied_in_its_turn() {
        if !crate::uisession::tests::as_on_the_phone("uishared::tests::a_landing_takes_a_source_that_is_copied_in_its_turn") { return }
        use reims_vgpu_vulkan::offload::{Late, LateBytes, LateDmaBuf};
        /// What becomes of the copy as the turn comes: it ran, it failed, or nothing.
        struct Comes { fake: Fake, late: Late, ran: Option<bool> }
        impl Turn for Comes {
            fn vulkan_drew(&self) -> bool { false }
            fn wait(&self, most: Duration) -> Result<(), String> {
                match self.ran { Some(true) => self.late.ready(), Some(false) => self.late.fail("the source changed"), None => {} }
                self.fake.wait(most)
            }
            fn done(&self, end: TurnEnd) { self.fake.done(end) }
        }
        const COPY_FD: i32 = 50;
        const COPIES_LEN: u64 = 0x40_0000;
        let Some(mut c) = case(100, 36, 128) else { return };
        c.rec.textures.get_mut(&1).unwrap().shared = None;
        c.rec.textures.get_mut(&3).unwrap().shared = None;
        let (w, h) = { let t = &c.rec.textures[&3]; (t.width as usize, t.height as usize) };
        let row = w * uipass::texel_bytes(c.rec.textures[&3].pixel_format as u32).unwrap() as usize;
        let size = 0x53_0000;
        let mut drawn = 0;
        for (offset, ran) in [(Some(0x3000), Some(true)), (Some(0x9000), Some(true)), (None, Some(true)), (Some(0x3000), Some(false)), (Some(0x3000), None), (None, Some(false))] {
            let bytes: Arc<Vec<u8>> = Arc::new((0..row * h).map(|i| (i * 7 + 3) as u8).collect());
            let late = Late::default();
            let copy = LateBytes::new(bytes.as_ptr() as usize, bytes.len(), row, bytes.clone());
            late.recorded(copy.with_dmabuf(offset.map(|offset| LateDmaBuf { id: 101, fd: COPY_FD, offset, size: COPIES_LEN })));
            let (rec, plan, ui) = c.made();
            let mut rec = (*rec).clone();
            rec.textures.get_mut(&3).unwrap().late = Some(late.clone());
            let rec = Arc::new(rec);
            let (k, seen) = kicker(&c.dir, &c.base, &[(COPY_FD, COPIES_LEN), (70, size)], false);
            let mut buffer = crate::uisession::LandingBuffer::made(70, Arc::new(()));
            let landing = buffer.next().unwrap();
            let at = Buffer { fd: 70, offset: 0, size, bytes_per_row: 3120, rows: 1740, loaded: false };
            let t = Comes { fake: Fake { drew: false, gives: Ok(()), seen: seen.clone(), ends: Default::default() }, late, ran };
            let mut make = || Ok(Ui { textures: crate::turn::textures(&rec, &plan)?, ..ui.clone() });
            let mut taken = None;
            let end = land(&c.maker(&k), &rec, &plan, &mut make, &at, &landing, &t, &Hands { looks: vec![1].into(), ..Hands::default() }, &mut |p| { taken = Some(p.snap.bufs.clone()); Ok(()) });
            assert_eq!(t.fake.ends.take(), [TurnEnd::Untouched]);
            let order = seen.lock().unwrap().order.join(" ");
            if ran != Some(true) {
                let Landed::NotDrawn(why) = end else { panic!("{offset:x?} {ran:?}: {end:?}") };
                assert!(why.0 == "ui-copy" && taken.is_none() && !order.contains("kick"), "{offset:x?} {ran:?}: {why:?}, {order}");
                continue;
            }
            assert!(matches!(end, Landed::Drawn { .. }), "{offset:x?}: {end:?}");
            assert_eq!(order.contains(&format!("import {COPY_FD}")), offset.is_some(), "{order}");
            let bufs = taken.unwrap();
            let holds = |want: &[u32]| bufs.iter().any(|b| b.words.windows(want.len()).any(|w| w == want));
            match offset {
                // The entry of the page `at` bytes into the mapped memory: of this copy's, and not of the one an earlier turn brought.
                Some(offset) => {
                    let va = seen.lock().unwrap().imported.iter().find(|i| i.0 == COPY_FD).unwrap().1;
                    let entry = |at: u64| uipass::image(&crate::turn::textures(&rec, &plan).unwrap()[0], va + at, Some(&Span { va: va + at, size: ((row * h) as u64).next_multiple_of(0x1000), row: w as u32, placed: false })).unwrap();
                    assert_eq!([0x3000, 0x9000].map(|at| holds(&entry(at))), [offset == 0x3000, offset == 0x9000], "{offset:#x}");
                }
                None => assert!(holds(&bytes.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect::<Vec<_>>()), "the job has not the copy's bytes"),
            }
            println!("KIND landing with a source copied in its turn, at {offset:x?}: {order}");
            drawn += 1;
        }
        assert_eq!(drawn, 3);
    }

    /// Into a landing buffer in rows of the pass's own width the job is, word for word, the one into an image of iOS's of that size and those rows, for every size that was captured. Other
    /// sizes go through the same check, and the picture is read by the buffer's rows. Any other length of a row is refused by name.
    #[test]
    fn a_landing_in_rows_of_its_own_is_the_job_into_an_image_of_that_size() {
        if !crate::uisession::tests::as_on_the_phone("uishared::tests::a_landing_in_rows_of_its_own_is_the_job_into_an_image_of_that_size") { return }
        /// Every byte says which row of the buffer it lies in.
        struct Rows(u64);
        impl Cpu for Rows {
            fn look(&self, _: i32, size: u64) -> Option<Vec<u8>> { Some((0..size).map(|i| (i / self.0 % 251) as u8).collect()) }
            fn mark(&self, _: i32, _: u64, _: &[u64]) -> bool { panic!() }
            fn fill(&self, _: i32, _: u64, _: u8) -> bool { true }
            fn words(&self, _: i32, _: u64, _: &[u64]) -> Option<Vec<[u8; 4]>> { panic!() }
        }
        let own = |w: u32, bpp: u64| (w as u64 * bpp).next_multiple_of(128);
        // 780 pixels rounded up are longer than the full rows, and those are taken for them.
        let sizes = TARGET_SIZES.iter().filter(|s| s.0 != 32 && s.0 < 769).map(|&(w, h)| (BGRA8, 4u64, w, h));
        let full = Desc::new(Target { width: 780, height: 1740, tiling: Tiling::Linear, format: Format::Bgra8 });
        let wide = |bytes_per_row| Buffer { fd: 70, offset: 0, size: 0x530000, bytes_per_row, rows: 1740, loaded: false }.target(&full, (780, 1740)).map(|d| d.row_pixels()).map_err(|n| n.0);
        assert_eq!((wide(3200), wide(3120)), (Err("landing-row".into()), Ok(780)));
        for (format, bpp, w, h) in sizes.chain([(BGRA8, 4, 126, 126), (BGRA8, 4, 512, 224), (BGRA8, 4, 178, 208), (BGRA8, 4, 104, 32), (uipass::RGBA16F, 8, 98, 98), (uipass::RGBA16F, 8, 300, 300)]) {
            let Some(mut c) = case(w, h, (own(w, bpp) / bpp) as u32) else { return };
            c.rec.textures.get_mut(&1).unwrap().shared = None;
            c.rec.textures.get_mut(&1).unwrap().pixel_format = format;
            c.rec.pipelines.values_mut().for_each(|p| Arc::make_mut(p).colors[0].1 = format);
            let source = c.rec.textures[&3].shared.unwrap();
            let (rec, plan, mut ui) = c.made();
            ui.format = format;
            let size = (own(w, bpp) * h as u64).next_multiple_of(0x10000);
            let (k, seen) = kicker(&c.dir, &c.base, &[(source.fd, source.size), (70, size)], false);
            let k = k.on(uipass::target_for(w, h), uipass::target_format(format).unwrap());
            let good = Buffer { fd: 70, offset: 0, size, bytes_per_row: own(w, bpp), rows: h, loaded: false };
            let mut laid = None;
            let mut go = |at: Buffer| {
                let mut buffer = crate::uisession::LandingBuffer::made(70, Arc::new(()));
                let landing = buffer.next().unwrap();
                let t = Fake { drew: false, gives: Ok(()), seen: seen.clone(), ends: Default::default() };
                land(&c.maker(&k), &rec, &plan, &mut || Ok(ui.clone()), &at, &landing, &t, &Rows(at.bytes_per_row), &mut |p| { laid = Some((p.snap.bufs.clone(), p.snap.parts.clone(), p.ta.clone(), format!("{:?}", p.desc))); Ok(()) })
            };
            let Landed::Drawn { ours, before: None } = go(good) else { panic!("{format} {w}x{h}: {:?}", go(good)) };
            let row = (w as u64 * bpp) as usize;
            assert!(ours.len() == row * h as usize && ours.chunks(row).enumerate().all(|(y, r)| r.iter().all(|&b| b == (y % 251) as u8)), "{format} {w}x{h}: not read by its rows");
            let class = |e: Landed| match e { Landed::NotDrawn(n) => n.0, e => format!("{e:?}") };
            for bytes_per_row in [good.bytes_per_row + 128, good.bytes_per_row - 32] { assert_eq!(class(go(Buffer { bytes_per_row, ..good })), "landing-row", "{format} {w}x{h}") }
            assert_eq!([class(go(Buffer { rows: h - 1, ..good })), class(go(Buffer { size: (own(w, bpp) * h as u64 - 1) / 0x1000 * 0x1000, ..good }))], ["landing-length"; 2], "{format} {w}x{h}");
            let same = if format == BGRA8 && TARGET_SIZES.contains(&(w, h)) {
                let Landed::Drawn { .. } = go(good) else { panic!() };
                let mut pics = pictures(&rec, &plan).unwrap();
                pics.target = Ok(Picture { id: 100, fd: 70, size, row: (own(w, bpp) / bpp) as u32, width: w, height: h, format: BGRA8, offset: 0 });
                let p = prepare(&c.maker(&k), &ui, &pics, &rec).unwrap();
                let (bufs, parts, ta, desc) = laid.take().unwrap();
                assert!(bufs == p.snap.bufs && parts == p.snap.parts && ta == p.ta, "{w}x{h}: not the job into an image");
                // `force` alone is another: the image's size was captured, a landing's need not be.
                assert_eq!(desc.replace("force: true", "force: false"), format!("{:?}", p.desc).replace("force: true", "force: false"), "{w}x{h}");
                "the job into an image"
            } else { "checked" };
            println!("KIND landing format {format} {w}x{h} in rows of {} bytes, {size:#x} in all: {same}", good.bytes_per_row);
        }
    }

    /// A landing of a size whose own layout would lie over what every job brings along (136x48) is refused by name before any call: the turn goes back untouched, nothing is kicked, and the session draws the
    /// next one. Before, the kernel refused the slot's second mapping, and that ended every submit of the process.
    #[test]
    fn a_landing_over_the_base_is_refused_and_the_next_one_drawn() {
        if !crate::uisession::tests::as_on_the_phone("uishared::tests::a_landing_over_the_base_is_refused_and_the_next_one_drawn") { return }
        let own = |w: u32| (w as u64 * 4).next_multiple_of(128);
        let size = |w: u32, h: u32| (own(w) * h as u64).next_multiple_of(0x10000);
        let all = [(126u32, 126u32, 70), (136, 48, 71), (126, 126, 72)];
        let cases: Vec<Case> = all.iter().filter_map(|&(w, h, _)| {
            let mut c = case(w, h, (own(w) / 4) as u32)?;
            c.rec.textures.get_mut(&1).unwrap().shared = None;
            Some(c)
        }).collect();
        if cases.len() < 3 { return }
        let source = cases[0].rec.textures[&3].shared.unwrap();
        let fds: Vec<_> = all.iter().map(|&(w, h, fd)| (fd, size(w, h))).chain([(source.fd, source.size)]).collect();
        let (k, seen) = kicker(&cases[0].dir, &cases[0].base, &fds, false);
        for (c, (w, h, fd)) in cases.iter().zip(all) {
            let (rec, plan, ui) = c.made();
            seen.lock().unwrap().order.clear();
            let mut buffer = crate::uisession::LandingBuffer::made(fd, Arc::new(()));
            let landing = buffer.next().unwrap();
            let t = Fake { drew: false, gives: Ok(()), seen: seen.clone(), ends: Default::default() };
            let at = Buffer { fd, offset: 0, size: size(w, h), bytes_per_row: own(w), rows: h, loaded: false };
            let end = land(&c.maker(&k), &rec, &plan, &mut || Ok(ui.clone()), &at, &landing, &t, &Hands { looks: vec![1, 2, 3].into(), ..Hands::default() }, &mut |_| Ok(()));
            assert_eq!(*t.ends.borrow(), [TurnEnd::Untouched]);
            let kicks = seen.lock().unwrap().order.iter().filter(|x| *x == "kick").count();
            println!("KIND landing {w}x{h} into {fd}: {kicks} kicks, {}", match &end { Landed::Drawn { .. } => "drawn".into(), e => format!("{e:?}") });
            match (w, h) {
                (136, 48) => assert!(kicks == 0 && matches!(&end, Landed::NotDrawn(n) if n.1.contains("own-size-over-base")), "{end:?}"),
                _ => assert!(kicks == 1 && matches!(end, Landed::Drawn { .. }), "{w}x{h} into {fd}: {end:?}"),
            }
        }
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
        assert_eq!(class(into(&c.maker(&k), &rec, &plan, &ui, true, None, &CPU, false, &mut |_| Ok(()))), "shared-fence");
        let t = turn(&seen, true, Ok(()));
        assert_eq!(into(&c.maker(&k), &rec, &plan, &ui, true, Some(&t), &CPU, false, &mut |_| Ok(())), End::Drawn);
        let order = std::mem::take(&mut seen.lock().unwrap().order);
        // Whether the turn is still ours is asked last, however long the imports took.
        let (one, two) = if crate::uisession::on() { ("import 40", "import 30") } else { ("import 30", "import 40") };
        assert_eq!(order, ["wait", one, two, "wait", "kick", "done Drawn"]);
        // iOS's image was mapped for the job alone: taken down behind it, before Vulkan went on. So with a session too, which keeps the source.
        let gone = |seen: &Seen| seen.lock().unwrap().gone.iter().filter(|g| g.0 == TARGET_FD).map(|g| g.1.clone()).collect::<Vec<_>>();
        assert_eq!(gone(&seen), ["kick"]);
        let mut imported = seen.lock().unwrap().imported.clone();
        imported.sort();
        assert_eq!(imported, [(TARGET_FD, RELOCATED_TARGET_VA, 0x55_0000), (SOURCE_FD, GUEST_WINDOW.0, 0x2000)]);
        assert!(k.exec.target_bytes(ROOM as usize).unwrap().iter().all(|&b| b == 0x11), "our own target is not touched");
        // Refused: nothing submitted, and the turn ends at once.
        let refused = |c: &Case, equal: bool, drew: bool, gives: Result<(), String>| {
            let (rec, plan, ui) = c.made();
            let t = turn(&seen, drew, gives);
            let n = class(into(&c.maker(&k), &rec, &plan, &ui, equal, Some(&t), &CPU, false, &mut |_| Ok(())));
            assert_eq!(*t.ends.borrow(), [TurnEnd::Untouched], "{n}");
            n
        };
        assert_eq!(refused(&c, false, true, Ok(())), "shared-unproved");
        assert_eq!(refused(&c, true, true, Err("no hand-over".into())), "shared-fence");
        let mut bare = (*rec).clone();
        let source = bare.textures.get_mut(&3).unwrap();
        (source.shared, source.late) = (None, None);
        let t = turn(&seen, true, Ok(()));
        assert_eq!(class(into(&c.maker(&k), &Arc::new(bare), &plan, &ui, true, Some(&t), &CPU, false, &mut |_| Ok(()))), "shared-copy", "nothing brought a copy");
        assert_eq!(*t.ends.borrow(), [TurnEnd::Untouched]);
        c.load();
        assert_eq!(refused(&c, true, true, Ok(())), "shared-load");
        assert_eq!(seen.lock().unwrap().kicks.len(), 1);
        // Vulkan left the pass out: what is there is loaded in place.
        let (rec, plan, ui) = c.made();
        let t = turn(&seen, false, Ok(()));
        assert_eq!(into(&c.maker(&k), &rec, &plan, &ui, true, Some(&t), &CPU, false, &mut |_| Ok(())), End::Drawn);
        // A hang, and a refused target.
        for (sizes, hangs, kicks) in [(c.sizes(), true, 1), (vec![], false, 0)] {
            let (k, seen) = kicker(&c.dir, &c.base, &sizes, hangs);
            let (t, before) = (turn(&seen, false, Ok(())), Arc::strong_count(&rec));
            assert!(matches!(into(&c.maker(&k), &rec, &plan, &ui, true, Some(&t), &CPU, false, &mut |_| Ok(())), End::Over(_)));
            // A job that hangs may still write there: its mapping stays.
            assert_eq!(gone(&seen), [""; 0]);
            // What was never kicked wrote nothing: Vulkan need not wait for the limit.
            let end = if kicks > 0 { TurnEnd::Broken } else { TurnEnd::Untouched };
            assert_eq!((t.ends.borrow().as_slice(), seen.lock().unwrap().kicks.len()), (&[end][..], kicks));
            assert!(k.exec.hung() && Arc::strong_count(&rec) > before);
            assert!(matches!(into(&c.maker(&k), &rec, &plan, &ui, true, Some(&t), &CPU, false, &mut |_| Ok(())), End::Over(w) if w.contains("Hung")));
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
        let pics = Pictures { target: t.target().map(|_| t), textures, placed: BTreeMap::new(), rings: BTreeMap::new() };
        let m = Maker { kicker, base, pipes, reload: None, rings: false };
        let p = prepare(&m, ui, &pics, &Arc::new(PassRecord::default())).unwrap_or_else(|e| panic!("{e:?}"));
        (p.snap, p.textures.len(), pics.target.is_ok())
    }
}
