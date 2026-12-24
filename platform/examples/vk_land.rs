// vk_land: can a pass of iOS's into a level of an image be ours without that image being shared? Our jobs draw into buffers Vulkan has exported, and Vulkan copies them into the
// levels, behind our last fence (SHARED-TARGETS.md, "Where the other passes land"). Run on the phone only with iOS shut down.
//
//   vk_land [--dry] PM4DIR JOB0 JOB1 JOB3
//   vk_land [--dry] --over PM4DIR JOB
//
// The second form is a proof of its own, of images that lie over the same bytes ([`over`]); all below is about the first.
//
// JOB0, JOB1, JOB3: recorded passes of iOS's blur chain, dumps of SMELT_UI_DUMP with Vulkan's picture: 68x72, 34x36 and 8x9, the sizes of levels 0, 1 and 3 of its image. No dump
// has 17x18: level 2 gets that much of JOB1's picture.
//
// The image is BGRA8, 68x72 with 4 levels, made with the usage and flags iDroid gives iOS's. Before each case Vulkan fills every level with a word of its own and each buffer with
// OLD. After it Vulkan copies all levels out, and every texel is held against what it must be. The cases, in this order, the first that is not right is the end:
//   level 0, 1, 2, 3   one job of ours, one copy: that level is the picture, the three others still have their words;
//   run                three jobs of ours, each behind the one before on the GPU, then one group of four copies: every level is its picture;
//   not drawn          the same three jobs, but the word says "not drawn": no copy, and Vulkan draws level 1 itself: that level is Vulkan's, the others have their words.
// Then the time of the copies alone, by Vulkan's timestamps, at the sizes of iOS's passes and at the GPU's clock as it is. It decides nothing.
// Submits: 10 of ours, 12 of Vulkan's for the cases and one for each line of the times. Nothing of iOS's is touched. No retry. --dry: nothing is sent.
//
// Exit: 0 right; 5 a texel is wrong; 2 usage or refused (nothing sent); 3 refused or an error; 4 hang (nothing is freed).

use smelt_cmd::desc::{Desc, Format, Target, Tiling};
use smelt_cmd::snap::Snapshot;
use smelt_platform::iosgpu::{IosBase, ReplayKicker};
use smelt_platform::pvrexec::{ExecError, PvrExecutor};
use smelt_platform::uipass::{BGRA8, ROOM, TARGET};
use smelt_platform::uisession::{Beside, Job, Landing, LandingBuffer};
use smelt_platform::{uifence, uireplay};
use std::path::Path;

const USAGE: &str = "vk_land [--dry] PM4DIR JOB0 JOB1 JOB3 | vk_land [--dry] --over PM4DIR JOB";
const LEVELS: usize = 4;
const SIZE: (usize, usize) = (68, 72);
/// What each level holds before a case, and each buffer. No picture here has a pixel of any (checked).
const WORDS: [u32; LEVELS] = [0x1357_9b01, 0x1357_9b12, 0x1357_9b23, 0x1357_9b34];
const OLD: u32 = 0x2468_acef;
/// What Vulkan draws itself where our word is "not drawn": BGRA bytes 20 40 80 ff.
const THEIRS: u32 = 0xff80_4020;
/// The job whose buffer lands in each level.
const FROM: [usize; LEVELS] = [0, 1, 1, 2];

fn side(level: usize) -> (usize, usize) { ((SIZE.0 >> level).max(1), (SIZE.1 >> level).max(1)) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case { Level(usize), Run, NotDrawn }

const CASES: [Case; 6] = [Case::Level(0), Case::Level(1), Case::Level(2), Case::Level(3), Case::Run, Case::NotDrawn];

impl Case {
    /// Our jobs, in their order.
    fn jobs(self) -> Vec<usize> { match self { Case::Level(n) => vec![FROM[n]], _ => vec![0, 1, 2] } }
    /// The levels that are copied: none where the word says "not drawn", whatever was drawn.
    fn lands(self) -> Vec<usize> { match self { Case::Level(n) => vec![n], Case::Run => (0..LEVELS).collect(), Case::NotDrawn => vec![] } }
    /// The level Vulkan draws itself.
    fn theirs(self) -> Option<usize> { (self == Case::NotDrawn).then_some(1) }
}

/// What level `l` must hold after a case. `pictures`: Vulkan's of the three jobs, in rows without gaps.
fn wanted(case: Case, l: usize, pictures: &[Vec<u32>; 3]) -> Vec<u32> {
    let (w, h) = side(l);
    if case.theirs() == Some(l) { return vec![THEIRS; w * h] }
    if !case.lands().contains(&l) { return vec![WORDS[l]; w * h] }
    // The upper left of its job's picture: all of it, but for level 2.
    let (from, row) = (&pictures[FROM[l]], side([0, 1, 3][FROM[l]]).0);
    (0..h).flat_map(|y| from[y * row..y * row + w].iter().copied()).collect()
}

/// The wrong texels of a level, and the first of them.
fn wrong(wanted: &[u32], got: &[u32]) -> (usize, Option<(usize, u32, u32)>) {
    let mut bad = wanted.iter().zip(got).enumerate().filter(|(_, (a, b))| a != b).map(|(i, (a, b))| (i, *a, *b));
    let first = bad.next();
    (first.is_some() as usize + bad.count() + wanted.len().abs_diff(got.len()), first)
}

fn words(b: &[u8]) -> Vec<u32> { b.as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w)).collect() }

/// Vulkan's pictures of the jobs, or why they cannot show anything.
fn pictures(jobs: [&Path; 3]) -> Result<[Vec<u32>; 3], String> {
    let mut all: [Vec<u32>; 3] = Default::default();
    for ((p, l), dir) in all.iter_mut().zip([0, 1, 3]).zip(jobs) {
        let (w, h) = side(l);
        *p = words(&std::fs::read(dir.join("vulkan.bgra")).map_err(|e| format!("{}/vulkan.bgra: {e}", dir.display()))?);
        if p.len() != w * h { return Err(format!("refused: {} has {} pixels, level {l} is {w}x{h}", dir.display(), p.len())) }
        if p.iter().any(|x| WORDS.contains(x) || [OLD, THEIRS].contains(x)) { return Err(format!("refused: {} has a word of this test's in its picture", dir.display())) }
        if p.iter().collect::<std::collections::BTreeSet<_>>().len() < 32 { return Err(format!("refused: {} has under 32 colours", dir.display())) }
    }
    Ok(all)
}

/// The jobs laid out and kicked, each behind the one before it on the GPU; `behind` gets the last one's number; then each is waited for.
fn ours(exec: &PvrExecutor, jobs: &[(&Desc, &Snapshot, &Landing)], behind: &mut dyn FnMut(&PvrExecutor, u64) -> Result<(), ExecError>) -> Result<Vec<Option<smelt_platform::uisession::Ends>>, ExecError> {
    exec.ui_with(uifence::settings(uifence::Wait::Gpu));
    let mut laid: Vec<u64> = vec![];
    for (desc, snap, into) in jobs {
        let after: Vec<u64> = laid.last().copied().into_iter().collect();
        laid.push(exec.ui_lay(&Job { desc, snap, fill: None, before: None, after: &after, anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside { landing: Some(into), ..Default::default() } })?);
    }
    for t in &laid { exec.ui_kick(*t, None)? }
    behind(exec, laid[laid.len() - 1])?;
    let mut ends = vec![];
    for t in laid {
        exec.ui_wait(t)?;
        ends.push(exec.ui_ends(t));
        exec.ui_release(t);
    }
    Ok(ends)
}

/// Two thirds of iOS's targets that are not shared lie in heaps, over bytes that other textures have too (step3k). Three images in one memory, as in iOS's Settings: A 512x224 with 6 levels, B 178x208 and
/// C 104x32 with 3 levels, both inside A's bytes and not over each other; before, between and behind them bytes that are no image's. JOB is one recorded pass of iOS's into 780x1740, not loaded, with Vulkan's
/// picture of it: every level of every image gets a piece of that picture from another place, so the landing's offset is tested too.
///
/// Twice, with other pieces the second time, for a heap is used again and again: first B and C land and then A over them; then A, C and B in one group, in the order of iOS's passes. After each group the images that
/// were landed last must be their pieces, on every level. What lay there before is destroyed by rule, and is not looked at. **But no byte outside the bytes Vulkan says the group's images need may change:** the
/// memory is read raw before and after each group.
mod over {
    use super::{Path, words};

    /// (width, height, levels) of A, B and C.
    pub const IMAGES: [(u32, u32, u32); 3] = [(512, 224, 6), (178, 208, 1), (104, 32, 3)];
    /// The groups of a round, by image; the last of a group that overlaps an earlier one is what remains.
    pub const GROUPS: [&[usize]; 3] = [&[1, 2], &[0], &[0, 2, 1]];
    /// Those whose picture is there after a group.
    pub const SEEN: [&[usize]; 3] = [&[1, 2], &[0], &[2, 1]];
    pub const ROUNDS: usize = 2;
    pub const ROW: usize = 780;
    /// Bytes ahead of A and behind it that are no image's.
    pub const GUARD: u64 = 0x1_0000;

    pub fn side(image: usize, level: u32) -> (usize, usize) {
        let (w, h, _) = IMAGES[image];
        ((w >> level).max(1) as usize, (h >> level).max(1) as usize)
    }

    /// Where in the picture an image's level is taken from in a round: (x, y), each another. Chosen for the recorded picture, so that also 16x7 texels have 16 colours.
    pub fn from(round: usize, image: usize, level: u32) -> (usize, usize) {
        let k = round * 10 + [0, 6, 7][image] + level as usize;
        ((97 * k + 140) % (ROW - 512), 300 + 73 * k)
    }

    pub fn piece(picture: &[u32], round: usize, image: usize, level: u32) -> Vec<u32> {
        let ((x, y), (w, h)) = (from(round, image, level), side(image, level));
        (y..y + h).flat_map(|y| picture[y * ROW + x..y * ROW + x + w].iter().copied()).collect()
    }

    /// Where the three lie: A behind the guard, B and C inside A's bytes, each at a multiple of what Vulkan asks. `needs`: (bytes, alignment). None: they do not fit so.
    pub fn places(needs: [(u64, u64); 3]) -> Option<[u64; 3]> {
        let up = |x: u64, a: u64| x.next_multiple_of(a.max(1));
        let a = up(GUARD, needs[0].1);
        // Not at its first byte, so that something of A's lies ahead of B too.
        let b = up(a + 0x1000, needs[1].1);
        let c = up(b + needs[1].0 + 0x1000, needs[2].1);
        (c + needs[2].0 <= a + needs[0].0).then_some([a, b, c])
    }

    /// The bytes that differ outside of the images of `group`, and the first of them.
    pub fn strayed(before: &[u8], after: &[u8], group: &[usize], at: [u64; 3], needs: [(u64, u64); 3]) -> (usize, Option<usize>) {
        let its = |i: usize| group.iter().any(|&k| (at[k]..at[k] + needs[k].0).contains(&(i as u64)));
        let mut bad = (0..before.len().max(after.len())).filter(|&i| !its(i) && before.get(i) != after.get(i));
        let first = bad.next();
        (first.is_some() as usize + bad.count(), first)
    }

    /// JOB's picture, or why it cannot show anything.
    pub fn picture(job: &Path) -> Result<Vec<u32>, String> {
        let p = words(&std::fs::read(job.join("vulkan.bgra")).map_err(|e| format!("{}/vulkan.bgra: {e}", job.display()))?);
        if p.len() != ROW * 1740 { return Err(format!("refused: {} has {} pixels, not 780x1740", job.display(), p.len())) }
        let mut all: Vec<Vec<u32>> = vec![];
        for round in 0..ROUNDS {
            for (i, &(.., levels)) in IMAGES.iter().enumerate() {
                for l in 0..levels {
                    let q = piece(&p, round, i, l);
                    if q.iter().collect::<std::collections::BTreeSet<_>>().len() < 16 { return Err(format!("refused: the piece for image {i}, level {l} has under 16 colours")) }
                    if all.contains(&q) { return Err(format!("refused: two pieces are alike, image {i}, level {l}")) }
                    all.push(q);
                }
            }
        }
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_over_the_same_bytes() {
        use over::*;
        // As large as their texels alone, padded to powers of two as the vendor's.
        let needs = [(4 * (512 * 256 * 4 / 3 + 64), 0x1000), (4 * 256 * 256, 0x1000), (4 * (128 * 32 * 4 / 3 + 64), 0x1000)].map(|(n, a): (u64, u64)| (n.next_multiple_of(a), a));
        let at = places(needs).unwrap();
        assert!(at[0] >= GUARD && at[1] > at[0] && at[1] + needs[1].0 <= at[2] && at[2] + needs[2].0 <= at[0] + needs[0].0, "{at:x?}");
        assert!(at.iter().zip(needs).all(|(a, n)| a % n.1 == 0));
        assert_eq!(places([needs[0], (needs[0].0, 0x1000), needs[2]]), None);
        // Every piece lies in the picture, and no two are alike in a picture without two equal pixels.
        let p: Vec<u32> = (0..780 * 1740).collect();
        let mut all = std::collections::BTreeSet::new();
        for round in 0..ROUNDS {
            for (i, &(.., levels)) in IMAGES.iter().enumerate() {
                for l in 0..levels {
                    let ((x, y), (w, h)) = (from(round, i, l), side(i, l));
                    assert!(x + w <= ROW && y + h <= 1740, "round {round}, image {i}, level {l}: {x}, {y}");
                    assert!(all.insert(piece(&p, round, i, l)));
                }
            }
        }
        // What remains of a group is no image that a later one of it lies over.
        for (group, seen) in GROUPS.iter().zip(SEEN) {
            for &i in seen { assert!(group.contains(&i) && (i != 0 || group.last() == Some(&0))) }
        }
        // One byte is seen on either side of an image's, and none of its own.
        let len = (at[0] + needs[0].0 + GUARD) as usize;
        let before = vec![7u8; len];
        let one = |i: u64, group: &[usize]| { let mut b = before.clone(); b[i as usize] = 8; strayed(&before, &b, group, at, needs) };
        for (i, group, bad) in [(at[1] - 1, &[1, 2][..], true), (at[1], &[1, 2], false), (at[1] + needs[1].0 - 1, &[1, 2], false), (at[1] + needs[1].0, &[1, 2], true), (at[0] - 1, &[0], true),
            (at[1], &[0], false), (at[0] + needs[0].0, &[0, 2, 1], true), (len as u64 - 1, &[0], true)] {
            assert_eq!(one(i, group), if bad { (1, Some(i as usize)) } else { (0, None) }, "byte {i:#x} of {group:?}");
        }
    }

    fn made() -> [Vec<u32>; 3] {
        [0, 1, 3].map(|l| { let (w, h) = side(l); (0..w * h).map(|i| (l as u32 + 1) << 24 | i as u32).collect() })
    }

    #[test]
    fn a_case_changes_its_levels_and_no_other() {
        let p = made();
        assert_eq!((0..LEVELS).map(side).collect::<Vec<_>>(), [(68, 72), (34, 36), (17, 18), (8, 9)]);
        for case in CASES {
            for l in 0..LEVELS {
                let (w, h) = side(l);
                let is = wanted(case, l, &p);
                assert_eq!(is.len(), w * h);
                let kept = is.iter().all(|x| *x == WORDS[l]);
                assert_eq!(kept, !case.lands().contains(&l) && case.theirs() != Some(l), "{case:?} level {l}");
                // One texel off is seen, wherever it is; so is a level that kept its word, or has the picture of a pass that was not to land.
                for i in [0, w - 1, w, w * h - 1] { let mut got = is.clone(); got[i] ^= 1; assert_eq!(wrong(&is, &got).0, 1) }
                assert_eq!(wrong(&is, &is), (0, None));
                if !kept { assert_eq!(wrong(&is, &vec![WORDS[l]; w * h]).0, w * h) }
            }
            // Every level that lands comes of a job of the case.
            assert!(case.lands().iter().all(|l| case.jobs().contains(&FROM[*l])));
        }
        // Level 2 is the upper left of the picture for level 1, row by row.
        let two = wanted(Case::Level(2), 2, &p);
        assert_eq!((two[16], two[17], two[17 * 17]), (p[1][16], p[1][34], p[1][17 * 34]));
        // Rows of another length would not pass: 17 texels without gaps from the picture's start.
        assert!(wrong(&two, &p[1][..17 * 18]).0 > 0);
        assert_eq!(CASES.iter().map(|c| c.jobs().len()).sum::<usize>(), 10);
    }
}

#[cfg(target_os = "android")]
mod vulkan {
    use super::{Case, FROM, LEVELS, OLD, SIZE, THEIRS, WORDS, side};
    use ash::{ext, khr, vk};
    use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};

    const FORMAT: vk::Format = vk::Format::B8G8R8A8_UNORM;
    /// Rows of our target, in texels.
    const ROW: u32 = 780;
    const REPEATS: u32 = 16;
    /// The images whose copies are timed: iOS's passes of the home screen (width, height, levels). The last is a whole screen, to compare with.
    pub const TIMED: [(u32, u32, u32); 5] = [(68, 72, 4), (126, 126, 1), (178, 208, 1), (224, 336, 4), (780, 1740, 1)];

    pub struct Vulkan {
        _entry: ash::Entry,
        _instance: ash::Instance,
        device: ash::Device,
        queue: vk::Queue,
        family: u32,
        pool: vk::CommandPool,
        semaphore: vk::Semaphore,
        semaphore_fd: khr::external_semaphore_fd::Device,
        /// The memory each of our three jobs draws into, and its buffer.
        pub targets: Vec<OwnedFd>,
        shared: Vec<vk::Buffer>,
        image: vk::Image,
        /// Level 1 alone, to draw into.
        one: vk::ImageView,
        /// The levels' words, and where the levels are read back to.
        fill: vk::Buffer,
        out: vk::Buffer,
        read: *const u32,
        queries: vk::QueryPool,
        /// Nanoseconds of a tick.
        period: f64,
        timed: Vec<vk::Image>,
        types: vk::PhysicalDeviceMemoryProperties,
    }

    /// Three images in one memory (`super::over`), a buffer over all of it, and where it is read back to.
    pub struct Heap {
        images: [vk::Image; 3],
        pub at: [u64; 3],
        pub needs: [(u64, u64); 3],
        raw: vk::Buffer,
        out: vk::Buffer,
        read: *const u8,
        /// The memory's bytes; behind them in `out` lie the images' levels, rows without gaps.
        pub len: u64,
    }

    fn e(what: &'static str) -> impl Fn(vk::Result) -> String { move |r| format!("{what}: {r:?}") }
    fn colour(level: u32, count: u32) -> vk::ImageSubresourceRange {
        vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).base_mip_level(level).level_count(count).layer_count(1)
    }
    /// Bytes ahead of level `l`, rows without gaps.
    fn at(l: usize) -> u64 { (0..l).map(|k| 4 * side(k).0 as u64 * side(k).1 as u64).sum() }
    fn region(level: u32, (w, h): (u32, u32), offset: u64, row: u32) -> vk::BufferImageCopy {
        vk::BufferImageCopy::default().buffer_offset(offset).buffer_row_length(row)
            .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).mip_level(level).layer_count(1)).image_extent(vk::Extent3D { width: w, height: h, depth: 1 })
    }

    impl Vulkan {
        /// Everything that is made. Nothing is destroyed: the process ends after the test.
        pub fn new(bytes: u64) -> Result<Vulkan, String> {
            let handle = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;
            // SAFETY: the system's own loader; every object below is made of live ones, with the structures its call names.
            unsafe {
                let entry = ash::Entry::load().map_err(|x| format!("libvulkan: {x}"))?;
                let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_3);
                let instance = entry.create_instance(&vk::InstanceCreateInfo::default().application_info(&app), None).map_err(e("vkCreateInstance"))?;
                let physical = *instance.enumerate_physical_devices().map_err(e("devices"))?.first().ok_or("no device")?;
                let families = instance.get_physical_device_queue_family_properties(physical);
                let family = families.iter().position(|q| q.queue_flags.contains(vk::QueueFlags::GRAPHICS)).ok_or("no queue")?;
                if families[family].timestamp_valid_bits < 64 { return Err(format!("timestamps of {} bits", families[family].timestamp_valid_bits)) }
                let family = family as u32;
                let period = instance.get_physical_device_properties(physical).limits.timestamp_period as f64;
                let queues = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&[1.0])];
                let names = [khr::external_semaphore_fd::NAME, khr::external_memory_fd::NAME, ext::external_memory_dma_buf::NAME, ext::queue_family_foreign::NAME, ext::attachment_feedback_loop_layout::NAME].map(|n| n.as_ptr());
                let mut loops = vk::PhysicalDeviceAttachmentFeedbackLoopLayoutFeaturesEXT::default().attachment_feedback_loop_layout(true);
                let mut newer = vk::PhysicalDeviceVulkan13Features::default().dynamic_rendering(true);
                let device = instance.create_device(physical, &vk::DeviceCreateInfo::default().queue_create_infos(&queues).enabled_extension_names(&names).push_next(&mut newer).push_next(&mut loops), None).map_err(e("vkCreateDevice"))?;
                let types = instance.get_physical_device_memory_properties(physical);
                let kind = |bits: u32, flags: vk::MemoryPropertyFlags| (0..types.memory_type_count).find(|&i| bits & 1 << i != 0 && types.memory_types[i as usize].property_flags.contains(flags)).ok_or(format!("no memory type of {bits:#x} with {:#x}", flags.as_raw()));
                let fds = khr::external_memory_fd::Device::new(&instance, &device);

                // What our jobs draw into: exported, each an allocation of its own, as in vk_wait.
                let (mut targets, mut shared) = (vec![], vec![]);
                for _ in 0..3 {
                    let mut external = vk::ExternalMemoryBufferCreateInfo::default().handle_types(handle);
                    let b = device.create_buffer(&vk::BufferCreateInfo::default().size(bytes).usage(vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST).push_next(&mut external), None).map_err(e("vkCreateBuffer, shared"))?;
                    let needs = device.get_buffer_memory_requirements(b);
                    let mut export = vk::ExportMemoryAllocateInfo::default().handle_types(handle);
                    let mut own = vk::MemoryDedicatedAllocateInfo::default().buffer(b);
                    let memory = device.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(needs.size).memory_type_index(kind(needs.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL)?)
                        .push_next(&mut export).push_next(&mut own), None).map_err(e("vkAllocateMemory, shared"))?;
                    device.bind_buffer_memory(b, memory, 0).map_err(e("vkBindBufferMemory, shared"))?;
                    targets.push(OwnedFd::from_raw_fd(fds.get_memory_fd(&vk::MemoryGetFdInfoKHR::default().memory(memory).handle_type(handle)).map_err(e("vkGetMemoryFdKHR"))?));
                    shared.push(b);
                }

                // As iDroid's runtime makes iOS's render targets: this usage and these flags are in its log lines (usage=0x80017).
                let views = [FORMAT, vk::Format::B8G8R8A8_SRGB];
                let make = |w: u32, h: u32, levels: u32| -> Result<vk::Image, String> {
                    let mut list = vk::ImageFormatListCreateInfo::default().view_formats(&views);
                    let usage = vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::ATTACHMENT_FEEDBACK_LOOP_EXT;
                    let info = vk::ImageCreateInfo::default().flags(vk::ImageCreateFlags::MUTABLE_FORMAT).image_type(vk::ImageType::TYPE_2D).format(FORMAT).extent(vk::Extent3D { width: w, height: h, depth: 1 }).mip_levels(levels)
                        .array_layers(1).samples(vk::SampleCountFlags::TYPE_1).tiling(vk::ImageTiling::OPTIMAL).usage(usage).push_next(&mut list);
                    let i = device.create_image(&info, None).map_err(e("vkCreateImage"))?;
                    let needs = device.get_image_memory_requirements(i);
                    let memory = device.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(needs.size).memory_type_index(kind(needs.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL)?), None).map_err(e("vkAllocateMemory, image"))?;
                    device.bind_image_memory(i, memory, 0).map_err(e("vkBindImageMemory"))?;
                    Ok(i)
                };
                let image = make(SIZE.0 as u32, SIZE.1 as u32, LEVELS as u32)?;
                let one = device.create_image_view(&vk::ImageViewCreateInfo::default().image(image).view_type(vk::ImageViewType::TYPE_2D).format(FORMAT).subresource_range(colour(1, 1)), None).map_err(e("vkCreateImageView"))?;
                let timed = TIMED.iter().map(|&(w, h, l)| make(w, h, l)).collect::<Result<Vec<_>, _>>()?;

                let seen = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
                let host = |usage: vk::BufferUsageFlags| -> Result<(vk::Buffer, *mut u32), String> {
                    let b = device.create_buffer(&vk::BufferCreateInfo::default().size(at(LEVELS)).usage(usage), None).map_err(e("vkCreateBuffer"))?;
                    let needs = device.get_buffer_memory_requirements(b);
                    let memory = device.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(needs.size).memory_type_index(kind(needs.memory_type_bits, seen)?), None).map_err(e("vkAllocateMemory"))?;
                    device.bind_buffer_memory(b, memory, 0).map_err(e("vkBindBufferMemory"))?;
                    Ok((b, device.map_memory(memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()).map_err(e("vkMapMemory"))? as *mut u32))
                };
                let ((fill, to), (out, read)) = (host(vk::BufferUsageFlags::TRANSFER_SRC)?, host(vk::BufferUsageFlags::TRANSFER_DST)?);
                for l in 0..LEVELS { for i in at(l) / 4..at(l + 1) / 4 { to.add(i as usize).write_volatile(WORDS[l]) } }
                Ok(Vulkan {
                    queue: device.get_device_queue(family, 0),
                    pool: device.create_command_pool(&vk::CommandPoolCreateInfo::default().queue_family_index(family), None).map_err(e("vkCreateCommandPool"))?,
                    semaphore: device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None).map_err(e("vkCreateSemaphore"))?,
                    semaphore_fd: khr::external_semaphore_fd::Device::new(&instance, &device),
                    queries: device.create_query_pool(&vk::QueryPoolCreateInfo::default().query_type(vk::QueryType::TIMESTAMP).query_count(2 * REPEATS), None).map_err(e("vkCreateQueryPool"))?,
                    _entry: entry, _instance: instance, device, family, targets, shared, image, one, fill, out, read, period, timed, types,
                })
            }
        }

        /// Records `what` into a new command buffer and sends it, behind `after` if there is one. Nothing is waited for.
        fn send(&self, after: Option<OwnedFd>, what: impl FnOnce(vk::CommandBuffer)) -> Result<(), String> {
            let (waits, stages) = ([self.semaphore], [vk::PipelineStageFlags::ALL_COMMANDS]);
            // SAFETY: a command buffer of its own; a successful import owns the file; the semaphore's temporary payload is waited for once, by this submit, and the submit
            // before it was waited for (`idle`).
            unsafe {
                let c = self.device.allocate_command_buffers(&vk::CommandBufferAllocateInfo::default().command_pool(self.pool).command_buffer_count(1)).map_err(e("vkAllocateCommandBuffers"))?;
                self.device.begin_command_buffer(c[0], &vk::CommandBufferBeginInfo::default()).map_err(e("vkBeginCommandBuffer"))?;
                what(c[0]);
                self.device.end_command_buffer(c[0]).map_err(e("vkEndCommandBuffer"))?;
                let mut submit = vk::SubmitInfo::default().command_buffers(&c);
                if let Some(file) = after {
                    let info = vk::ImportSemaphoreFdInfoKHR::default().semaphore(self.semaphore).flags(vk::SemaphoreImportFlags::TEMPORARY).handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD).fd(file.as_raw_fd());
                    self.semaphore_fd.import_semaphore_fd(&info).map_err(e("vkImportSemaphoreFdKHR"))?;
                    let _ = file.into_raw_fd();
                    submit = submit.wait_semaphores(&waits).wait_dst_stage_mask(&stages);
                }
                self.device.queue_submit(self.queue, &[submit], vk::Fence::null()).map_err(e("vkQueueSubmit"))
            }
        }

        /// Until Vulkan itself says that all its work is done.
        pub fn idle(&self) -> Result<(), String> {
            // SAFETY: the queue is used by this thread alone.
            unsafe { self.device.queue_wait_idle(self.queue) }.map_err(e("vkQueueWaitIdle"))
        }

        /// Every earlier command before every later one, and `image` from one layout to another.
        fn barrier(&self, c: vk::CommandBuffer, image: vk::Image, old: vk::ImageLayout, new: vk::ImageLayout) {
            let all = vk::PipelineStageFlags::ALL_COMMANDS;
            let (w, rw) = (vk::AccessFlags::MEMORY_WRITE, vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE);
            let b = [vk::ImageMemoryBarrier::default().image(image).old_layout(old).new_layout(new).src_access_mask(w).dst_access_mask(rw)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED).dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED).subresource_range(colour(0, vk::REMAINING_MIP_LEVELS))];
            // SAFETY: `c` records outside any rendering; the image is live.
            unsafe { self.device.cmd_pipeline_barrier(c, all, all, vk::DependencyFlags::empty(), &[vk::MemoryBarrier::default().src_access_mask(w).dst_access_mask(rw)], &[], &b) }
        }

        /// The buffers from the other driver, or (`back`) to it.
        fn hand(&self, c: vk::CommandBuffer, back: bool) {
            let (foreign, all) = (vk::QUEUE_FAMILY_FOREIGN_EXT, vk::PipelineStageFlags::ALL_COMMANDS);
            let (from, to) = if back { (self.family, foreign) } else { (foreign, self.family) };
            let (a, b) = if back { (vk::AccessFlags::MEMORY_WRITE, vk::AccessFlags::empty()) } else { (vk::AccessFlags::empty(), vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE) };
            let each: Vec<_> = self.shared.iter().map(|s| vk::BufferMemoryBarrier::default().buffer(*s).size(vk::WHOLE_SIZE).src_queue_family_index(from).dst_queue_family_index(to).src_access_mask(a).dst_access_mask(b)).collect();
            // SAFETY: as above.
            unsafe { self.device.cmd_pipeline_barrier(c, all, all, vk::DependencyFlags::empty(), &[], &each, &[]) }
        }

        /// Every level its word, every buffer OLD.
        pub fn reset(&self) -> Result<(), String> {
            let into = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
            self.send(None, |c| {
                self.hand(c, false);
                self.barrier(c, self.image, vk::ImageLayout::UNDEFINED, into);
                let all: Vec<_> = (0..LEVELS).map(|l| region(l as u32, (side(l).0 as u32, side(l).1 as u32), at(l), 0)).collect();
                // SAFETY: inside the buffers and the image, in the layout named.
                unsafe {
                    self.device.cmd_copy_buffer_to_image(c, self.fill, self.image, into, &all);
                    self.shared.iter().for_each(|s| self.device.cmd_fill_buffer(c, *s, 0, vk::WHOLE_SIZE, OLD));
                }
                self.barrier(c, self.image, into, vk::ImageLayout::GENERAL);
                self.hand(c, true);
            })?;
            self.idle()
        }

        /// What follows our jobs in `case`: the copies, or Vulkan's own drawing; then all levels are read.
        pub fn after(&self, case: Case, fence: OwnedFd) -> Result<(), String> {
            let (home, into, out) = (vk::ImageLayout::GENERAL, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::ImageLayout::TRANSFER_SRC_OPTIMAL);
            self.send(Some(fence), |c| {
                self.hand(c, false);
                let lands = case.lands();
                if !lands.is_empty() {
                    self.barrier(c, self.image, home, into);
                    for l in lands {
                        let size = (side(l).0 as u32, side(l).1 as u32);
                        // SAFETY: as above; our target's rows are ROW texels long.
                        unsafe { self.device.cmd_copy_buffer_to_image(c, self.shared[FROM[l]], self.image, into, &[region(l as u32, size, 0, ROW)]) }
                    }
                    self.barrier(c, self.image, into, home);
                }
                if let Some(l) = case.theirs() {
                    let clear = vk::ClearValue { color: vk::ClearColorValue { float32: [2, 1, 0, 3].map(|i| THEIRS.to_le_bytes()[i] as f32 / 255.0) } };
                    let colours = [vk::RenderingAttachmentInfo::default().image_view(self.one).image_layout(home).load_op(vk::AttachmentLoadOp::CLEAR).store_op(vk::AttachmentStoreOp::STORE).clear_value(clear)];
                    let area = vk::Rect2D { offset: vk::Offset2D::default(), extent: vk::Extent2D { width: side(l).0 as u32, height: side(l).1 as u32 } };
                    // SAFETY: the view is of level 1, in its layout.
                    unsafe {
                        self.device.cmd_begin_rendering(c, &vk::RenderingInfo::default().render_area(area).layer_count(1).color_attachments(&colours));
                        self.device.cmd_end_rendering(c);
                    }
                }
                self.barrier(c, self.image, home, out);
                let all: Vec<_> = (0..LEVELS).map(|l| region(l as u32, (side(l).0 as u32, side(l).1 as u32), at(l), 0)).collect();
                // SAFETY: as above.
                unsafe { self.device.cmd_copy_image_to_buffer(c, self.image, out, self.out, &all) };
                self.barrier(c, self.image, out, home);
                // The CPU reads them.
                let host = [vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::TRANSFER_WRITE).dst_access_mask(vk::AccessFlags::HOST_READ)];
                // SAFETY: as above.
                unsafe { self.device.cmd_pipeline_barrier(c, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::HOST, vk::DependencyFlags::empty(), &host, &[], &[]) };
                self.hand(c, true);
            })
        }

        /// Level `l` as read after the last case.
        pub fn level(&self, l: usize) -> Vec<u32> {
            // SAFETY: inside the mapping, which stays; the queue is idle.
            (at(l) / 4..at(l + 1) / 4).map(|i| unsafe { self.read.add(i as usize).read_volatile() }).collect()
        }

        fn kind(&self, bits: u32, flags: vk::MemoryPropertyFlags) -> Result<u32, String> {
            (0..self.types.memory_type_count).find(|&i| bits & 1 << i != 0 && self.types.memory_types[i as usize].property_flags.contains(flags)).ok_or(format!("no memory type of {bits:#x} with {:#x}", flags.as_raw()))
        }

        pub fn heap(&self) -> Result<Heap, String> {
            use super::over::{GUARD, IMAGES, places};
            // SAFETY: every object is made of live ones, with the structures its call names.
            unsafe {
                let views = [FORMAT, vk::Format::B8G8R8A8_SRGB];
                let mut images = [vk::Image::null(); 3];
                for (i, &(w, h, levels)) in images.iter_mut().zip(&IMAGES) {
                    let mut list = vk::ImageFormatListCreateInfo::default().view_formats(&views);
                    let usage = vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::ATTACHMENT_FEEDBACK_LOOP_EXT;
                    *i = self.device.create_image(&vk::ImageCreateInfo::default().flags(vk::ImageCreateFlags::MUTABLE_FORMAT).image_type(vk::ImageType::TYPE_2D).format(FORMAT).extent(vk::Extent3D { width: w, height: h, depth: 1 })
                        .mip_levels(levels).array_layers(1).samples(vk::SampleCountFlags::TYPE_1).tiling(vk::ImageTiling::OPTIMAL).usage(usage).push_next(&mut list), None).map_err(e("vkCreateImage, heap"))?;
                }
                let asked = images.map(|i| self.device.get_image_memory_requirements(i));
                let needs = asked.map(|n| (n.size, n.alignment));
                let at = places(needs).ok_or(format!("refused: three images that need {needs:x?} do not lie as this test wants them"))?;
                let len = (at[0] + needs[0].0 + GUARD).next_multiple_of(0x1000);
                let raw = self.device.create_buffer(&vk::BufferCreateInfo::default().size(len).usage(vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST), None).map_err(e("vkCreateBuffer, heap"))?;
                let whole = self.device.get_buffer_memory_requirements(raw);
                let bits = asked.iter().fold(whole.memory_type_bits, |b, n| b & n.memory_type_bits);
                let memory = self.device.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(whole.size.max(len)).memory_type_index(self.kind(bits, vk::MemoryPropertyFlags::DEVICE_LOCAL)?), None).map_err(e("vkAllocateMemory, heap"))?;
                self.device.bind_buffer_memory(raw, memory, 0).map_err(e("vkBindBufferMemory, heap"))?;
                for (i, a) in images.iter().zip(at) { self.device.bind_image_memory(*i, memory, a).map_err(e("vkBindImageMemory, heap"))? }
                let size = len + (0..3).map(|i| Self::bytes_of(i)).sum::<u64>();
                let out = self.device.create_buffer(&vk::BufferCreateInfo::default().size(size).usage(vk::BufferUsageFlags::TRANSFER_DST), None).map_err(e("vkCreateBuffer"))?;
                let n = self.device.get_buffer_memory_requirements(out);
                let seen = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
                let index = self.kind(n.memory_type_bits, seen | vk::MemoryPropertyFlags::HOST_CACHED).or_else(|_| self.kind(n.memory_type_bits, seen))?;
                let memory = self.device.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(n.size).memory_type_index(index), None).map_err(e("vkAllocateMemory"))?;
                self.device.bind_buffer_memory(out, memory, 0).map_err(e("vkBindBufferMemory"))?;
                let read = self.device.map_memory(memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()).map_err(e("vkMapMemory"))? as *const u8;
                Ok(Heap { images, at, needs, raw, out, read, len })
            }
        }

        fn bytes_of(image: usize) -> u64 { (0..super::over::IMAGES[image].2).map(|l| { let (w, h) = super::over::side(image, l); 4 * (w * h) as u64 }).sum() }

        /// The images of `lands`, one after the other, all levels of each, their pieces for `round` out of the first of our targets. Behind `after`, if there is one.
        pub fn group(&self, heap: &Heap, round: usize, lands: &[usize], after: Option<OwnedFd>) -> Result<(), String> {
            use super::over::{IMAGES, from, side};
            let into = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
            self.send(after, |c| {
                self.hand(c, false);
                for &i in lands {
                    // As rt lands a level: what it held is not kept, so nothing is asked of its layout.
                    self.barrier(c, heap.images[i], vk::ImageLayout::UNDEFINED, into);
                    let regions: Vec<_> = (0..IMAGES[i].2).map(|l| { let ((x, y), (w, h)) = (from(round, i, l), side(i, l)); region(l, (w as u32, h as u32), 4 * (y * ROW as usize + x) as u64, ROW) }).collect();
                    // SAFETY: the pieces lie in our target and the levels in the image, which is in the layout named.
                    unsafe { self.device.cmd_copy_buffer_to_image(c, self.shared[0], heap.images[i], into, &regions) };
                    self.barrier(c, heap.images[i], into, vk::ImageLayout::GENERAL);
                }
                self.hand(c, true);
            })
        }

        /// Fills all of the heap's memory with bytes of no image.
        pub fn fill(&self, heap: &Heap) -> Result<(), String> {
            // SAFETY: the buffer is live, and nothing uses the memory now.
            self.send(None, |c| unsafe { self.device.cmd_fill_buffer(c, heap.raw, 0, vk::WHOLE_SIZE, OLD) })?;
            self.idle()
        }

        /// The heap's bytes, and every level of the images of `seen`, in their order.
        pub fn look(&self, heap: &Heap, seen: &[usize]) -> Result<(Vec<u8>, Vec<Vec<u8>>), String> {
            use super::over::{IMAGES, side};
            let (home, out) = (vk::ImageLayout::GENERAL, vk::ImageLayout::TRANSFER_SRC_OPTIMAL);
            self.send(None, |c| {
                let all = vk::PipelineStageFlags::ALL_COMMANDS;
                let memory = |from, to| [vk::MemoryBarrier::default().src_access_mask(from).dst_access_mask(to)];
                // SAFETY: as in `group`; the raw bytes are only read, so the images keep what they hold.
                unsafe {
                    self.device.cmd_pipeline_barrier(c, all, all, vk::DependencyFlags::empty(), &memory(vk::AccessFlags::MEMORY_WRITE, vk::AccessFlags::MEMORY_READ), &[], &[]);
                    self.device.cmd_copy_buffer(c, heap.raw, heap.out, &[vk::BufferCopy::default().size(heap.len)]);
                }
                let mut offset = heap.len;
                for &i in seen {
                    self.barrier(c, heap.images[i], home, out);
                    let regions: Vec<_> = (0..IMAGES[i].2).map(|l| { let (w, h) = side(i, l); let r = region(l, (w as u32, h as u32), offset, 0); offset += 4 * (w * h) as u64; r }).collect();
                    // SAFETY: as above.
                    unsafe { self.device.cmd_copy_image_to_buffer(c, heap.images[i], out, heap.out, &regions) };
                    self.barrier(c, heap.images[i], out, home);
                }
                // SAFETY: as above.
                unsafe { self.device.cmd_pipeline_barrier(c, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::HOST, vk::DependencyFlags::empty(), &memory(vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::HOST_READ), &[], &[]) };
            })?;
            self.idle()?;
            // SAFETY: inside the mapping, which stays; the queue is idle.
            let bytes = |at: u64, n: usize| unsafe { std::slice::from_raw_parts(heap.read.add(at as usize), n) }.to_vec();
            let mut offset = heap.len;
            let levels = seen.iter().flat_map(|&i| (0..IMAGES[i].2).map(move |l| side(i, l))).map(|(w, h)| { let b = bytes(offset, 4 * w * h); offset += b.len() as u64; b }).collect();
            Ok((bytes(0, heap.len as usize), levels))
        }

        /// The copies into image `k` of [`TIMED`] alone, all its levels in one group, sixteen times: microseconds, in order of size. None: nothing between the timestamps.
        pub fn time(&self, k: Option<usize>) -> Result<Vec<f64>, String> {
            let into = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
            self.send(None, |c| {
                // SAFETY: the pool's queries are of no pending submit; the copies lie inside our target and the image.
                unsafe { self.device.cmd_reset_query_pool(c, self.queries, 0, 2 * REPEATS) };
                self.hand(c, false);
                self.barrier(c, k.map_or(self.image, |k| self.timed[k]), k.map_or(vk::ImageLayout::GENERAL, |_| vk::ImageLayout::UNDEFINED), into);
                for r in 0..REPEATS {
                    let all = vk::PipelineStageFlags::ALL_COMMANDS;
                    unsafe { self.device.cmd_write_timestamp(c, all, self.queries, 2 * r) };
                    if let Some(k) = k {
                        let (w, h, levels) = TIMED[k];
                        self.barrier(c, self.timed[k], into, into);
                        for l in 0..levels { unsafe { self.device.cmd_copy_buffer_to_image(c, self.shared[l as usize % 3], self.timed[k], into, &[region(l, ((w >> l).max(1), (h >> l).max(1)), 0, ROW)]) } }
                        self.barrier(c, self.timed[k], into, into);
                    }
                    unsafe { self.device.cmd_write_timestamp(c, all, self.queries, 2 * r + 1) };
                }
                if k.is_none() { self.barrier(c, self.image, into, vk::ImageLayout::GENERAL) }
                self.hand(c, true);
            })?;
            self.idle()?;
            let mut t = [0u64; 2 * REPEATS as usize];
            // SAFETY: the submit is done, so every query has its value.
            unsafe { self.device.get_query_pool_results(self.queries, 0, &mut t, vk::QueryResultFlags::TYPE_64) }.map_err(e("vkGetQueryPoolResults"))?;
            let mut us: Vec<f64> = t.as_chunks::<2>().0.iter().map(|[a, b]| b.wrapping_sub(*a) as f64 * self.period / 1000.0).collect();
            us.sort_by(f64::total_cmp);
            Ok(us)
        }
    }
}

/// A kicker with no GPU behind it, as in vk_wait.
fn dry(dir: &Path, base: &IosBase) -> Result<ReplayKicker, String> {
    let p = Box::leak(vec![0u64; ROOM / 8 + 1024].into_boxed_slice()).as_mut_ptr() as usize;
    // SAFETY: leaked, so it lives as long as the process; ROOM bytes from the first page on lie in it.
    let region = unsafe { smelt_platform::HostRegion::new((p.next_multiple_of(4096)) as *mut u8, ROOM, None) };
    let make = || Ok(Box::new(smelt_kmd::Recorder::new(false).ended_with(1)) as Box<dyn smelt_kmd::Transport>);
    let mut exec = PvrExecutor::new(Box::new(make), dir.into(), Default::default(), region);
    (exec.hang_us, exec.total_us) = (u64::MAX, u64::MAX);
    let mut desc = Desc::new(Target { width: base.size.0, height: base.size.1, tiling: Tiling::Linear, format: Format::Bgra8 });
    desc.layout.image = ReplayKicker::target_va_for(base);
    ReplayKicker::new(std::sync::Arc::new(exec), desc, Default::default(), base)
}

#[cfg(target_os = "android")]
fn clock() -> String {
    std::fs::read_to_string("/sys/class/devfreq/34f00000.gpu0/cur_freq").ok().and_then(|s| s.trim().parse::<u64>().ok()).map_or("not readable".into(), |hz| format!("{} MHz", hz / 1_000_000))
}

/// A recorded job that this kicker finished: its Desc and words. One that loads its target is refused: it would need its earlier picture there.
fn known(d: &Path, kicker: &mut ReplayKicker) -> Result<(Desc, Snapshot), String> {
    let s = Snapshot::load_tri(d)?;
    let known = uireplay::known(kicker, &s, BGRA8, &mut |l| println!("{l}")).ok_or_else(|| format!("refused: {}: not a job this kicker finished", d.display()))?;
    if known.load { return Err(format!("refused: {} loads its target", d.display())) }
    let bytes = known.desc.layout.image_size;
    if bytes != uireplay::PAGES || known.desc.target.row_pitch() as usize != uireplay::ROW { return Err(format!("refused: {} has {bytes:#x} bytes in rows of {}", d.display(), known.desc.target.row_pitch())) }
    Ok((known.desc, s))
}

/// The second form: [`over`].
fn run_over(is_dry: bool, pm4: &Path, job: &Path) -> Result<i32, (i32, String)> {
    let u = |e: String| (2, e);
    let picture = over::picture(job).map_err(u)?;
    let mut base = IosBase::load_pm4(pm4).map_err(u)?;
    base.size = TARGET;
    let make = || if is_dry { dry(pm4, &base) } else { ReplayKicker::for_pm4(pm4, &base) }.map_err(u);
    let (desc, snap) = known(job, &mut make()?).map_err(u)?;
    println!("{} submits of ours, one a round; {} groups of copies a round", over::ROUNDS, over::GROUPS.len());
    if is_dry {
        let mut d = desc.clone();
        d.layout.image_size = 0x10_0000;
        let exec = std::mem::ManuallyDrop::new(make()?.exec);
        let mut buffer = LandingBuffer::made(90, std::sync::Arc::new(()));
        for round in 0..over::ROUNDS {
            let landing = buffer.next().ok_or_else(|| u("the buffer is still held".into()))?;
            ours(&exec, &[(&d, &snap, &landing)], &mut |_, _| Ok(())).map_err(|e| u(format!("round {round}: {e:?}")))?;
        }
        println!("dry: nothing is sent");
        return Ok(0);
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (&picture, desc, snap);
        Err(u("only --dry works here".into()))
    }
    #[cfg(target_os = "android")]
    {
        use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
        let v = |e: String| (3, e);
        // Kept for good: the process ends after the test, and after an error nothing may be freed.
        let vk = std::mem::ManuallyDrop::new(vulkan::Vulkan::new(uireplay::PAGES).map_err(v)?);
        let heap = std::mem::ManuallyDrop::new(vk.heap().map_err(v)?);
        println!("clock {}; the images need {:x?} (bytes, alignment) and lie at {:x?} of {:#x}", clock(), heap.needs, heap.at, heap.len);
        let mut d = desc.clone();
        d.layout.image_size = std::io::Seek::seek(&mut std::fs::File::from(vk.targets[0].try_clone().map_err(|e| v(e.to_string()))?), std::io::SeekFrom::End(0)).map_err(|e| v(format!("the size of Vulkan's dma-buf: {e}")))?;
        if d.layout.image_size < uireplay::PAGES || d.layout.image_size % 0x1000 != 0 { return Err(v("refused: Vulkan's dma-buf is not whole pages of at least the picture".into())) }
        let exec = std::mem::ManuallyDrop::new(make()?.exec);
        // The descriptor is `vk`'s, which stays for good.
        let mut buffer = LandingBuffer::made(vk.targets[0].as_raw_fd(), std::sync::Arc::new(()));
        vk.fill(&heap).map_err(v)?;
        for round in 0..over::ROUNDS {
            // Vulkan was waited for (`idle`) after its last copy out of it.
            let landing = buffer.next().ok_or_else(|| v("the buffer is still held".into()))?;
            let mut before = vk.look(&heap, &[]).map_err(v)?.0;
            let mut sent = Err("Vulkan was not reached".to_string());
            let ran = ours(&exec, &[(&d, &snap, &landing)], &mut |exec, last| {
                // SAFETY: a dup made for the caller.
                sent = vk.group(&heap, round, over::GROUPS[0], Some(unsafe { OwnedFd::from_raw_fd(exec.ui_fence(last)?) }));
                Ok(())
            });
            ran.map_err(|e| (if matches!(e, ExecError::Hang { .. }) { 4 } else { 3 }, format!("round {round}: our job: {e:?}")))?;
            sent.map_err(v)?;
            for (g, (group, seen)) in over::GROUPS.iter().zip(over::SEEN).enumerate() {
                if g > 0 { vk.group(&heap, round, group, None).map_err(v)? }
                vk.idle().map_err(v)?;
                let (after, levels) = vk.look(&heap, seen).map_err(v)?;
                let mut bad = 0;
                for ((i, l), got) in seen.iter().flat_map(|&i| (0..over::IMAGES[i].2).map(move |l| (i, l))).zip(&levels) {
                    let (n, first) = wrong(&over::piece(&picture, round, i, l), &words(got));
                    println!("  round {round}, group {group:?}: image {i}, level {l}: {n} texels wrong{}", first.map_or(String::new(), |(k, a, b)| format!("; the first is {k}: {b:#010x}, not {a:#010x}")));
                    bad += n;
                }
                let (n, first) = over::strayed(&before, &after, group, heap.at, heap.needs);
                println!("  round {round}, group {group:?}: {n} bytes changed outside the images of the group{}", first.map_or(String::new(), |i| format!("; the first at {i:#x}")));
                if bad + n > 0 {
                    println!("RESULT: WRONG in round {round}, group {group:?}: {bad} texels, {n} bytes outside");
                    return Ok(5);
                }
                before = after;
            }
        }
        println!("RESULT: RIGHT: what was landed last is there on every level, and no byte outside the images of a group changed");
        println!("clock {}", clock());
        Ok(0)
    }
}

fn run() -> Result<i32, (i32, String)> {
    let u = |e: String| (2, e);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (is_dry, paths): (Vec<&String>, Vec<&String>) = args.iter().partition(|a| *a == "--dry");
    if let [form, pm4, job] = paths[..] && form == "--over" { return run_over(!is_dry.is_empty(), Path::new(pm4), Path::new(job)) }
    let [pm4, a, b, c] = paths[..] else { return Err(u(USAGE.into())) };
    let (pm4, dirs) = (Path::new(pm4), [a, b, c].map(Path::new));
    let pictures = pictures(dirs).map_err(u)?;
    let mut base = IosBase::load_pm4(pm4).map_err(u)?;
    base.size = TARGET;
    let make = || if is_dry.is_empty() { ReplayKicker::for_pm4(pm4, &base) } else { dry(pm4, &base) }.map_err(u);
    let mut jobs = vec![];
    for d in dirs { jobs.push(known(d, &mut make()?).map_err(u)?) }
    println!("{} submits of ours in {} cases", CASES.iter().map(|c| c.jobs().len()).sum::<usize>(), CASES.len());
    // The kernel maps a dma-buf whole or not at all, and Vulkan may have made it larger than asked.
    let whole = |sizes: [u64; 3]| -> Vec<Desc> { jobs.iter().zip(sizes).map(|((d, _), n)| { let mut d = d.clone(); d.layout.image_size = n; d }).collect() };
    if !is_dry.is_empty() {
        // The cases on the recorder: what can be refused is refused here. It takes any number for a file, and says that each has 1 MiB.
        let descs = whole([0x10_0000; 3]);
        let exec = std::mem::ManuallyDrop::new(make()?.exec);
        let mut buffers = [90, 91, 92].map(|fd| LandingBuffer::made(fd, std::sync::Arc::new(())));
        for case in CASES {
            let landings = buffers.each_mut().map(|b| b.next());
            let of = case.jobs().into_iter().map(|j| Some((&descs[j], &jobs[j].1, landings[j].as_ref()?))).collect::<Option<Vec<_>>>().ok_or_else(|| u(format!("{case:?}: a buffer is still held")))?;
            let ends = ours(&exec, &of, &mut |_, _| Ok(())).map_err(|e| u(format!("{case:?}: {e:?}")))?;
            println!("dry: {case:?}: {} jobs, then {} copies{}", ends.len(), case.lands().len(), if case.theirs().is_some() { ", Vulkan draws itself" } else { "" });
        }
        println!("dry: nothing is sent");
        return Ok(0);
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (&pictures, wanted(CASES[0], 0, &pictures));
        Err(u("only --dry works here".into()))
    }
    #[cfg(target_os = "android")]
    {
        use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
        let v = |e: String| (3, e);
        // Kept for good: the process ends after the test, and after an error nothing may be freed.
        let vk = std::mem::ManuallyDrop::new(vulkan::Vulkan::new(uireplay::PAGES).map_err(v)?);
        let mut sizes = [0; 3];
        for (n, f) in sizes.iter_mut().zip(&vk.targets) {
            *n = std::io::Seek::seek(&mut std::fs::File::from(f.try_clone().map_err(|e| v(e.to_string()))?), std::io::SeekFrom::End(0)).map_err(|e| v(format!("the size of Vulkan's dma-buf: {e}")))?;
            if *n < uireplay::PAGES || *n % 0x1000 != 0 { return Err(v(format!("refused: Vulkan's dma-buf has {n:#x} bytes, not whole pages of at least {:#x}", uireplay::PAGES))) }
        }
        let descs = whole(sizes);
        let exec = std::mem::ManuallyDrop::new(make()?.exec);
        println!("clock {}", clock());
        // The descriptors are `vk`'s, which stays for good.
        let mut buffers = [0, 1, 2].map(|j| LandingBuffer::made(vk.targets[j].as_raw_fd(), std::sync::Arc::new(())));
        for case in CASES {
            vk.reset().map_err(v)?;
            // Of the case before, Vulkan's work was waited for (`idle`).
            let landings = buffers.each_mut().map(|b| b.next());
            let of = case.jobs().into_iter().map(|j| Some((&descs[j], &jobs[j].1, landings[j].as_ref()?))).collect::<Option<Vec<_>>>().ok_or_else(|| v(format!("{case:?}: a buffer is still held")))?;
            let mut sent = Err("Vulkan was not reached".to_string());
            let ends = ours(&exec, &of, &mut |exec, last| {
                // SAFETY: a dup made for the caller.
                sent = vk.after(case, unsafe { OwnedFd::from_raw_fd(exec.ui_fence(last)?) });
                // Our jobs are waited for in any case; what went wrong in Vulkan is said after it.
                Ok(())
            });
            let ends = ends.map_err(|e| (if matches!(e, ExecError::Hang { .. }) { 4 } else { 3 }, format!("{case:?}: our jobs: {e:?}")))?;
            sent.map_err(v)?;
            vk.idle().map_err(v)?;
            let first = ends[0].map_or(0, |e| e.kicked);
            println!("{case:?}: ours, from the first kick, us: {}", ends.iter().map(|e| e.map_or("no time".into(), |e| format!("kick {} to {}, 3D done {}", (e.kicked - first) / 1000, (e.returned - first) / 1000, e.d3.saturating_sub(first) / 1000))).collect::<Vec<_>>().join("; "));
            let mut bad = 0;
            for l in 0..LEVELS {
                let (want, got) = (wanted(case, l, &pictures), vk.level(l));
                let (n, first) = wrong(&want, &got);
                let what = if case.theirs() == Some(l) { "Vulkan's own" } else if case.lands().contains(&l) { "ours" } else { "its word" };
                println!("  level {l}: {} of {} texels are not {what}{}", n, want.len(), first.map_or(String::new(), |(i, a, b)| format!("; the first is {i}: {b:#010x}, not {a:#010x}")));
                bad += n;
            }
            if bad > 0 {
                println!("RESULT: WRONG in {case:?}: {bad} texels");
                return Ok(5);
            }
        }
        println!("RESULT: RIGHT: each level is ours alone or in a group, every other level untouched; without the word Vulkan's own");
        let line = |us: Vec<f64>| format!("least {:.1} us, median {:.1}, most {:.1}", us[0], us[us.len() / 2], us[us.len() - 1]);
        println!("times of the copies alone, 16 each, clock {}", clock());
        println!("  nothing: {}", line(vk.time(None).map_err(v)?));
        for (k, (w, h, levels)) in vulkan::TIMED.iter().enumerate() { println!("  {w}x{h}, {levels} levels: {}", line(vk.time(Some(k)).map_err(v)?)) }
        println!("clock {}", clock());
        Ok(0)
    }
}

fn main() {
    let code = run().unwrap_or_else(|(c, e)| { eprintln!("vk_land: {e}"); c });
    // Not a return: nothing of the GPU's is freed on the way out.
    std::process::exit(code);
}
