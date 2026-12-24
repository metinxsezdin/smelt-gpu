// vk_land: can a pass of iOS's into a level of an image be ours without that image being shared? Our jobs draw into buffers Vulkan has exported, and Vulkan copies them into the
// levels, behind our last fence (SHARED-TARGETS.md, "Where the other passes land"). Run on the phone only with iOS shut down.
//
//   vk_land [--dry] PM4DIR JOB0 JOB1 JOB3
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

const USAGE: &str = "vk_land [--dry] PM4DIR JOB0 JOB1 JOB3";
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

#[cfg(test)]
mod tests {
    use super::*;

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
                    _entry: entry, _instance: instance, device, family, targets, shared, image, one, fill, out, read, period, timed,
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

fn run() -> Result<i32, (i32, String)> {
    let u = |e: String| (2, e);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (is_dry, paths): (Vec<&String>, Vec<&String>) = args.iter().partition(|a| *a == "--dry");
    let [pm4, a, b, c] = paths[..] else { return Err(u(USAGE.into())) };
    let (pm4, dirs) = (Path::new(pm4), [a, b, c].map(Path::new));
    let pictures = pictures(dirs).map_err(u)?;
    let mut base = IosBase::load_pm4(pm4).map_err(u)?;
    base.size = TARGET;
    let mut say = |l: String| println!("{l}");
    let make = || if is_dry.is_empty() { ReplayKicker::for_pm4(pm4, &base) } else { dry(pm4, &base) }.map_err(u);
    let mut jobs = vec![];
    for d in dirs {
        let s = Snapshot::load_tri(d).map_err(u)?;
        let known = uireplay::known(&mut make()?, &s, BGRA8, &mut say).ok_or_else(|| u(format!("refused: {}: not a job this kicker finished", d.display())))?;
        // One that loads would need its earlier picture in the buffer; no level of iOS's is loaded.
        if known.load { return Err(u(format!("refused: {} loads its target", d.display()))) }
        let bytes = known.desc.layout.image_size;
        if bytes != uireplay::PAGES || known.desc.target.row_pitch() as usize != uireplay::ROW { return Err(u(format!("refused: {} has {bytes:#x} bytes in rows of {}", d.display(), known.desc.target.row_pitch()))) }
        jobs.push((known.desc, s));
    }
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
