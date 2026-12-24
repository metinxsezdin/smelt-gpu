// vk_wait: does Vulkan's queue wait on the GPU for a fence of ours? Our last job draws into a dma-buf made for this test, and right behind its kick a Vulkan submit in the same process copies
// that picture twice. Run on the phone only with iOS shut down.
//
//   vk_wait [--dry] PM4DIR JOBDIR DISPLAYDIR
//
// A round: Vulkan fills the picture's memory with one word, OLD. A recorded composite is drawn and waited for. Then BUSY recorded jobs that sample it go to the GPU at once, and right behind them
// the last job, which samples it too. None of them waits for another, so none is held back by our CPU (it was in vkw2), and the last one ends when the GPU is through with those before it, some
// milliseconds after its kick. Then the kernel is asked whether its fence is still open; if it is not, nothing of Vulkan's is sent and the run says nothing. Two rounds: first the control,
// in which Vulkan is not told of the fence, then with a dup of the last job's 3D fence imported into a binary semaphore (SYNC_FD, temporary) that the submit waits for.
//
// The rule, fixed before the run:
//   control: the copies have OLD somewhere: without the fence Vulkan is too early, so the content would show it;
//   fence:   every pixel of the copies is our finished picture (read by Vulkan once more after everything, no OLD in it), though the submit came back so long before our last 3D that the
//            copies would have been done, by the time they take alone and OVERLAP_US;
//   time:    on its own: the submit's file says it ended after our 3D by at least half of what the copies take alone. If the content is right and this is not, the GPU waits, but the file is
//            not the end of Vulkan's work, which who waits for it has to know.
// With the fence the copies are also looked at in a few places the moment their file is done.
// vkw1 compared times alone; in vkw2 the last job was kicked after the others were done, so the fence was open too short.
// Submits: 24 of ours (a round: the composite, BUSY jobs one by one to have their slots made, BUSY and the last), 10 of Vulkan's. Nothing of iOS's is touched. No retry; the first late or bad
// fence is the end. --dry: no GPU at all.
//
// Exit: 0 waits, content and time; 7 waits by content, the time does not say so; 5 it did not wait; 6 says nothing; 2 usage or refused (nothing sent); 3 refused or an error; 4 hang
// (nothing is freed).

use smelt_cmd::desc::{Desc, Format, Target, Tiling};
use smelt_cmd::snap::Snapshot;
use smelt_platform::iosgpu::{IosBase, ReplayKicker};
use smelt_platform::uifence::{self, Wait};
use smelt_platform::uipass::{BGRA8, ROOM, TARGET};
use smelt_platform::uireplay;
use smelt_platform::uisession::{Beside, Ends, Job, Settings, Source};
use smelt_platform::{ExecError, PvrExecutor};
use std::path::Path;

const USAGE: &str = "vk_wait [--dry] PM4DIR JOBDIR DISPLAYDIR";
/// Jobs that keep the GPU busy before the last one.
const BUSY: usize = 5;
/// So much longer than the copies take alone the fence must have been open when Vulkan's submit came back, in microseconds.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const OVERLAP_US: i64 = 300;

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown { Waits, ContentAlone, DoesNotWait, Nothing }

/// What a chain gave: times by the kernel in microseconds, and the copies' pixels.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    /// Vulkan's end after our last 3D; below 0 it was done before.
    behind: i64,
    /// Our last 3D after the return of Vulkan's submit: so long our fence was open.
    open: i64,
    /// Pixels as in our finished picture, as before it was drawn, and neither.
    done: usize,
    old: usize,
    other: usize,
}

/// `alone`: what the copies take with nothing beside them.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn verdict(alone: i64, control: Seen, fenced: Seen) -> Shown {
    if fenced.old + fenced.other > 0 { return Shown::DoesNotWait }
    if control.old == 0 || fenced.done == 0 || fenced.open < alone + OVERLAP_US { return Shown::Nothing }
    if 2 * fenced.behind >= alone { Shown::Waits } else { Shown::ContentAlone }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_content_decides_and_the_time_is_said_for_itself() {
        let control = Seen { behind: -2500, open: 4000, done: 0, old: 100, other: 0 };
        let fenced = Seen { behind: 1500, open: 4000, done: 100, old: 0, other: 0 };
        let of = |c: Seen, f: Seen| verdict(1500, c, f);
        assert_eq!(of(control, fenced), Shown::Waits);
        assert_eq!(of(Seen { done: 60, old: 1, other: 39, ..control }, Seen { behind: 750, open: 1800, ..fenced }), Shown::Waits);
        // As vkw1: the file was done with our 3D.
        assert_eq!([of(control, Seen { behind: 0, ..fenced }), of(control, Seen { behind: 749, ..fenced })], [Shown::ContentAlone; 2]);
        // One pixel that is not our picture's, whatever the times and the control say.
        assert_eq!([of(control, Seen { done: 99, old: 1, ..fenced }), of(control, Seen { done: 99, other: 1, ..fenced }), of(fenced, Seen { done: 0, old: 100, ..fenced })], [Shown::DoesNotWait; 3]);
        // The control saw the finished picture, too; the submit came too late to have been too early; nothing was read.
        assert_eq!([of(Seen { done: 100, old: 0, ..control }, fenced), of(control, Seen { open: 1799, ..fenced }), of(control, Seen { done: 0, ..fenced })], [Shown::Nothing; 3]);
    }
}

#[cfg(target_os = "android")]
mod vulkan {
    use ash::{ext, khr, vk};
    use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};

    /// What the picture's memory holds before our job, and the copies before Vulkan's: no picture of iOS's has a pixel of either (checked for OLD).
    pub const OLD: u32 = 0x1357_9bdf;
    const BLANK: u32 = 0x2468_ace0;
    /// Copies of a submit; one more place is for the finished picture.
    pub const COPIES: usize = 2;

    /// A submit: when it returned, when its fence's file was there, and that; None: it was done by then.
    pub struct Sent {
        pub at: u64,
        pub asked: u64,
        pub file: Option<OwnedFd>,
    }

    #[derive(Clone, Copy)]
    pub enum Work { Old, Copies, Finished }

    pub struct Vulkan {
        _entry: ash::Entry,
        _instance: ash::Instance,
        device: ash::Device,
        queue: vk::Queue,
        commands: Vec<vk::CommandBuffer>,
        fence: vk::Fence,
        semaphore: vk::Semaphore,
        semaphore_fd: khr::external_semaphore_fd::Device,
        fence_fd: khr::external_fence_fd::Device,
        /// The memory our job draws into.
        pub picture: OwnedFd,
        copies: *const u32,
        /// Pixels from one copy to the next, and those of the picture: behind them the last page is nobody's.
        stride: usize,
        words: usize,
    }

    impl Vulkan {
        /// For a picture of `words` pixels in `bytes`, whole pages. Everything is made here, so that a submit is the call alone. Nothing is destroyed: the process ends after the test.
        pub fn new(bytes: u64, words: usize) -> Result<Vulkan, String> {
            let e = |what: &'static str| move |r: vk::Result| format!("{what}: {r:?}");
            let handle = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;
            // SAFETY: the system's own loader; every object below is made of live ones, with the structures its call names.
            unsafe {
                let entry = ash::Entry::load().map_err(|x| format!("libvulkan: {x}"))?;
                let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_3);
                let instance = entry.create_instance(&vk::InstanceCreateInfo::default().application_info(&app), None).map_err(e("vkCreateInstance"))?;
                let physical = *instance.enumerate_physical_devices().map_err(e("devices"))?.first().ok_or("no device")?;
                let family = instance.get_physical_device_queue_family_properties(physical).iter().position(|q| q.queue_flags.contains(vk::QueueFlags::GRAPHICS)).ok_or("no queue")? as u32;
                let queues = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&[1.0])];
                let names = [khr::external_semaphore_fd::NAME, khr::external_fence_fd::NAME, khr::external_memory_fd::NAME, ext::external_memory_dma_buf::NAME, ext::queue_family_foreign::NAME].map(|n| n.as_ptr());
                let device = instance.create_device(physical, &vk::DeviceCreateInfo::default().queue_create_infos(&queues).enabled_extension_names(&names), None).map_err(e("vkCreateDevice"))?;
                let types = instance.get_physical_device_memory_properties(physical);
                let kind = |bits: u32, flags: vk::MemoryPropertyFlags| (0..types.memory_type_count).find(|&i| bits & 1 << i != 0 && types.memory_types[i as usize].property_flags.contains(flags)).ok_or(format!("no memory type of {bits:#x} with {:#x}", flags.as_raw()));

                // The picture: exported, as iDroid's own are, and an allocation of its own.
                let mut external = vk::ExternalMemoryBufferCreateInfo::default().handle_types(handle);
                let shared = device.create_buffer(&vk::BufferCreateInfo::default().size(bytes).usage(vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST).push_next(&mut external), None).map_err(e("vkCreateBuffer, shared"))?;
                let needs = device.get_buffer_memory_requirements(shared);
                let mut export = vk::ExportMemoryAllocateInfo::default().handle_types(handle);
                let mut own = vk::MemoryDedicatedAllocateInfo::default().buffer(shared);
                let memory = device.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(needs.size).memory_type_index(kind(needs.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL)?)
                    .push_next(&mut export).push_next(&mut own), None).map_err(e("vkAllocateMemory, shared"))?;
                device.bind_buffer_memory(shared, memory, 0).map_err(e("vkBindBufferMemory, shared"))?;
                let fds = khr::external_memory_fd::Device::new(&instance, &device);
                let picture = OwnedFd::from_raw_fd(fds.get_memory_fd(&vk::MemoryGetFdInfoKHR::default().memory(memory).handle_type(handle)).map_err(e("vkGetMemoryFdKHR"))?);

                let all = bytes * (COPIES as u64 + 1);
                let to = device.create_buffer(&vk::BufferCreateInfo::default().size(all).usage(vk::BufferUsageFlags::TRANSFER_DST), None).map_err(e("vkCreateBuffer"))?;
                let needs = device.get_buffer_memory_requirements(to);
                let seen = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
                let index = kind(needs.memory_type_bits, seen | vk::MemoryPropertyFlags::HOST_CACHED).or_else(|_| kind(needs.memory_type_bits, seen))?;
                let memory = device.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(needs.size).memory_type_index(index), None).map_err(e("vkAllocateMemory"))?;
                device.bind_buffer_memory(to, memory, 0).map_err(e("vkBindBufferMemory"))?;
                let copies = device.map_memory(memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()).map_err(e("vkMapMemory"))? as *const u32;

                let pool = device.create_command_pool(&vk::CommandPoolCreateInfo::default().queue_family_index(family), None).map_err(e("vkCreateCommandPool"))?;
                let commands = device.allocate_command_buffers(&vk::CommandBufferAllocateInfo::default().command_pool(pool).command_buffer_count(3)).map_err(e("vkAllocateCommandBuffers"))?;
                let (every, transfer, host) = (vk::PipelineStageFlags::ALL_COMMANDS, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::HOST);
                let (read, write) = (vk::AccessFlags::TRANSFER_READ, vk::AccessFlags::TRANSFER_WRITE);
                let hand = |from: u32, to: u32, a: vk::AccessFlags, b: vk::AccessFlags| [vk::BufferMemoryBarrier::default().buffer(shared).size(vk::WHOLE_SIZE).src_queue_family_index(from).dst_queue_family_index(to).src_access_mask(a).dst_access_mask(b)];
                let none = vk::AccessFlags::empty();
                for (c, what) in commands.iter().zip([Work::Old, Work::Copies, Work::Finished]) {
                    device.begin_command_buffer(*c, &vk::CommandBufferBeginInfo::default()).map_err(e("vkBeginCommandBuffer"))?;
                    // Ours from the other driver: behind the semaphore, whose stage is every stage.
                    device.cmd_pipeline_barrier(*c, every, transfer, vk::DependencyFlags::empty(), &[], &hand(vk::QUEUE_FAMILY_FOREIGN_EXT, family, none, read | write), &[]);
                    match what {
                        Work::Old => {
                            device.cmd_fill_buffer(*c, shared, 0, vk::WHOLE_SIZE, OLD);
                            device.cmd_fill_buffer(*c, to, 0, vk::WHOLE_SIZE, BLANK);
                        }
                        Work::Copies => {
                            let regions: Vec<_> = (0..COPIES as u64).map(|k| vk::BufferCopy::default().dst_offset(k * bytes).size(bytes)).collect();
                            device.cmd_copy_buffer(*c, shared, to, &regions);
                        }
                        Work::Finished => device.cmd_copy_buffer(*c, shared, to, &[vk::BufferCopy::default().dst_offset(COPIES as u64 * bytes).size(bytes)]),
                    }
                    device.cmd_pipeline_barrier(*c, transfer, host, vk::DependencyFlags::empty(), &[vk::MemoryBarrier::default().src_access_mask(write).dst_access_mask(vk::AccessFlags::HOST_READ)], &[], &[]);
                    device.cmd_pipeline_barrier(*c, transfer, every, vk::DependencyFlags::empty(), &[], &hand(family, vk::QUEUE_FAMILY_FOREIGN_EXT, write, none), &[]);
                    device.end_command_buffer(*c).map_err(e("vkEndCommandBuffer"))?;
                }
                let mut export = vk::ExportFenceCreateInfo::default().handle_types(vk::ExternalFenceHandleTypeFlags::SYNC_FD);
                let fence = device.create_fence(&vk::FenceCreateInfo::default().push_next(&mut export), None).map_err(e("vkCreateFence"))?;
                let semaphore = device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None).map_err(e("vkCreateSemaphore"))?;
                Ok(Vulkan {
                    queue: device.get_device_queue(family, 0),
                    semaphore_fd: khr::external_semaphore_fd::Device::new(&instance, &device),
                    fence_fd: khr::external_fence_fd::Device::new(&instance, &device),
                    _entry: entry, _instance: instance, device, commands, fence, semaphore, picture, copies, stride: bytes as usize / 4, words: words.min(bytes as usize / 4),
                })
            }
        }

        /// Sends `what`, behind `after` if there is one. Nothing is waited for. The submit before must have been waited for ([`Vulkan::idle`]).
        pub fn send(&self, what: Work, after: Option<OwnedFd>) -> Result<Sent, String> {
            let e = |what: &'static str| move |r: vk::Result| format!("{what}: {r:?}");
            let (waits, stages) = ([self.semaphore], [vk::PipelineStageFlags::ALL_COMMANDS]);
            let commands = [self.commands[what as usize]];
            let mut submit = vk::SubmitInfo::default().command_buffers(&commands);
            // SAFETY: the command buffer and the fence are of no pending submission (the caller waited for the one before); a successful import owns the
            // file; the semaphore's temporary payload is waited for once, by this submit; SYNC_FD's export takes the fence's payload and resets it.
            unsafe {
                if let Some(file) = after {
                    let info = vk::ImportSemaphoreFdInfoKHR::default().semaphore(self.semaphore).flags(vk::SemaphoreImportFlags::TEMPORARY)
                        .handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD).fd(file.as_raw_fd());
                    self.semaphore_fd.import_semaphore_fd(&info).map_err(e("vkImportSemaphoreFdKHR"))?;
                    let _ = file.into_raw_fd();
                    submit = submit.wait_semaphores(&waits).wait_dst_stage_mask(&stages);
                }
                self.device.queue_submit(self.queue, &[submit], self.fence).map_err(e("vkQueueSubmit"))?;
                let at = smelt_kmd::transport::monotonic_ns();
                let fd = self.fence_fd.get_fence_fd(&vk::FenceGetFdInfoKHR::default().fence(self.fence).handle_type(vk::ExternalFenceHandleTypeFlags::SYNC_FD)).map_err(e("vkGetFenceFdKHR"))?;
                // -1 is the specification's word for "done already".
                Ok(Sent { at, asked: smelt_kmd::transport::monotonic_ns(), file: (fd >= 0).then(|| OwnedFd::from_raw_fd(fd)) })
            }
        }

        /// Until Vulkan itself says that all its work is done.
        pub fn idle(&self) -> Result<(), String> {
            // SAFETY: the queue is used by this thread alone.
            unsafe { self.device.queue_wait_idle(self.queue) }.map_err(|r| format!("vkQueueWaitIdle: {r:?}"))
        }

        /// Pixel `i` of place `k`: the copies, then the finished picture.
        pub fn pixel(&self, k: usize, i: usize) -> u32 {
            assert!(k <= COPIES && i < self.words);
            // SAFETY: inside the mapping, which stays; the GPU may be writing it, so it is read once, as it is.
            unsafe { self.copies.add(k * self.stride + i).read_volatile() }
        }

        pub fn words(&self) -> usize {
            self.words
        }
    }
}

/// When Vulkan's submit was done, by the kernel (CLOCK_MONOTONIC, ns), or the latest it can have been. It is waited for at most a second.
#[cfg(target_os = "android")]
fn done_at(sent: &vulkan::Sent) -> Result<u64, String> {
    use smelt_kmd::Transport as _;
    use std::os::fd::AsRawFd as _;
    let Some(file) = &sent.file else { return Ok(sent.asked) };
    let t = smelt_kmd::transport::Ioctl::open().map_err(|e| format!("the kernel driver: errno {e}"))?;
    match t.poll(file.as_raw_fd(), 1000) {
        Ok(true) => {}
        r => return Err(format!("Vulkan's fence: {r:?} after a second")),
    }
    match t.status(file.as_raw_fd()) {
        Some(1) => t.signalled_at(file.as_raw_fd()).ok_or_else(|| "no time of Vulkan's fence".into()),
        s => Err(format!("Vulkan's fence ended with {s:?}")),
    }
}

/// The recorded jobs of a round: the composite with what it loads, and the display's, which samples a picture at `va`; the last one is that, too, with a target of the dma-buf's size.
struct Jobs<'a> {
    first: (&'a Desc, &'a Snapshot, Option<&'a [u8]>),
    shown: (&'a Desc, &'a Snapshot, u64),
    last: &'a Desc,
}

/// Sends a round. `behind` is called right after the last kick with the last job's number. The busy jobs' times and the last one's.
fn round(exec: &PvrExecutor, j: &Jobs, picture: i32, behind: &mut dyn FnMut(&PvrExecutor, u64) -> Result<(), ExecError>) -> Result<Vec<Option<Ends>>, ExecError> {
    // The composite's slot, one for each busy job, and the last one's.
    exec.ui_with(Settings { slots: BUSY + 2, ..uifence::settings(Wait::Gpu) });
    fn job<'a>(desc: &'a Desc, snap: &'a Snapshot, before: Option<(&'a [u8], usize, usize)>, source: Option<Source>, into: Option<i32>) -> Job<'a> {
        Job { desc, snap, fill: into.is_none().then_some(0x5a), before, after: &[], anew: false, changes: None, source, onto: None, unordered: false, beside: Beside { into, ..Default::default() } }
    }
    let (d, s, before) = j.first;
    let drawn = exec.ui_lay(&job(d, s, before.map(|b| (b, uireplay::ROW, d.target.row_pitch() as usize)), None, None))?;
    exec.ui_kick(drawn, None)?;
    exec.ui_wait(drawn)?;
    let (d, s, va) = j.shown;
    let source = || Some(Source { va, len: uireplay::PAGES, job: drawn });
    // Once each before, so that their slots are made and written.
    let mut held = Vec::new();
    for _ in 0..BUSY {
        let t = exec.ui_lay(&job(d, s, None, source(), None))?;
        exec.ui_kick(t, None)?;
        exec.ui_wait(t)?;
        held.push(t);
    }
    held.into_iter().for_each(|t| exec.ui_release(t));
    let mut all = Vec::new();
    for _ in 0..BUSY { all.push(exec.ui_lay(&job(d, s, None, source(), None))?) }
    let last = exec.ui_lay(&job(j.last, s, None, source(), Some(picture)))?;
    all.push(last);
    for &t in &all { exec.ui_kick(t, None)? }
    behind(exec, last)?;
    exec.ui_wait(last)?;
    Ok(all.iter().map(|&t| exec.ui_ends(t)).collect())
}

/// One round, and Vulkan's copies right behind its last kick. None: our last fence was not open any more, so nothing was sent.
#[cfg(target_os = "android")]
fn chain(exec: &PvrExecutor, jobs: &Jobs, vk: &vulkan::Vulkan, fenced: bool) -> Result<Option<Seen>, (i32, String)> {
    use smelt_kmd::Transport as _;
    use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
    use vulkan::{Work, COPIES, OLD};
    let v = |e: String| (3, e);
    done_at(&vk.send(Work::Old, None).map_err(v)?).map_err(v)?;
    vk.idle().map_err(v)?;
    let kernel = smelt_kmd::transport::Ioctl::open().map_err(|e| (3, format!("the kernel driver: errno {e}")))?;
    let mut sent = None;
    // A few places of every copy, taken the moment the file is done.
    let places: Vec<(usize, usize)> = (0..COPIES).flat_map(|k| (0..256).map(move |i| (k, i))).map(|(k, i)| (k, (2 * i + 1) * vk.words() / 512)).collect();
    let mut first: Vec<u32> = Vec::new();
    let ran = round(exec, jobs, vk.picture.as_raw_fd(), &mut |exec, last| {
        // SAFETY: a dup made for the caller.
        let fence = unsafe { OwnedFd::from_raw_fd(exec.ui_fence(last)?) };
        // 0: not yet. Anything else, an error among it, and Vulkan gets nothing to do.
        if kernel.status(fence.as_raw_fd()) != Some(0) { return Ok(()) }
        let s = vk.send(Work::Copies, fenced.then_some(fence));
        if let Ok(s) = &s && fenced && done_at(s).is_ok() {
            first = places.iter().map(|&(k, i)| vk.pixel(k, i)).collect();
        }
        // Our jobs are waited for in any case; what went wrong in Vulkan is said after them.
        sent = Some(s);
        Ok(())
    });
    let ran = ran.map_err(|e| (if matches!(e, ExecError::Hang { .. }) { 4 } else { 3 }, format!("our jobs: {e:?}")))?;
    let start = ran.iter().flatten().map(|e| e.kicked).min().unwrap_or(0);
    let us = |t: u64| (t as i64 - start as i64) / 1000;
    for (i, e) in ran.iter().enumerate() {
        match e {
            Some(e) => println!("job {}{}: kick {} to {} us, TA ended {} us, 3D ended {} us", i + 1, if i == BUSY { ", the last" } else { "" }, us(e.kicked), us(e.returned), us(e.ta), us(e.d3)),
            None => println!("job {}: the kernel gave no times", i + 1),
        }
    }
    let Some(sent) = sent else {
        println!("our last fence was done before Vulkan's submit: nothing of Vulkan's was sent");
        return Ok(None);
    };
    let (at, theirs) = sent.and_then(|f| Ok((f.at, done_at(&f)?))).map_err(v)?;
    let ours = ran.last().copied().flatten().ok_or_else(|| (3, "the kernel gave no time of our last job".to_string()))?;
    vk.idle().map_err(v)?;
    done_at(&vk.send(Work::Finished, None).map_err(v)?).map_err(v)?;
    vk.idle().map_err(v)?;
    println!("Vulkan's submit returned {} us, its file was done {} us", us(at), us(theirs));
    let finished: Vec<u32> = (0..vk.words()).map(|i| vk.pixel(COPIES, i)).collect();
    if let Some(i) = finished.iter().position(|&p| p == OLD) { return Err((3, format!("our finished picture has the old word at pixel {i}: it was not drawn, or holds that colour"))) }
    if finished.iter().all(|p| *p == finished[0]) { return Err((3, format!("our finished picture is {:#010x} everywhere", finished[0]))) }
    if fenced {
        let good = first.iter().zip(&places).filter(|(p, (_, i))| **p == finished[*i]).count();
        println!("the moment the file was done, {good} of {} places held our finished picture", places.len());
    }
    let mut seen = Seen { behind: us(theirs) - us(ours.d3), open: us(ours.d3) - us(at), done: 0, old: 0, other: 0 };
    for k in 0..COPIES {
        for (i, f) in finished.iter().enumerate() {
            match vk.pixel(k, i) { p if p == *f => seen.done += 1, OLD => seen.old += 1, _ => seen.other += 1 }
        }
    }
    println!("{seen:?}");
    Ok(Some(seen))
}

/// A kicker with no GPU behind it, as in ui_fence.
fn dry(dir: &Path, base: &IosBase) -> Result<ReplayKicker, String> {
    let p = Box::leak(vec![0u64; ROOM / 8 + 1024].into_boxed_slice()).as_mut_ptr() as usize;
    // SAFETY: leaked, so it lives as long as the process; ROOM bytes from the first page on lie in it.
    let region = unsafe { smelt_platform::HostRegion::new((p.next_multiple_of(4096)) as *mut u8, ROOM, None) };
    let make = || Ok(Box::new(smelt_kmd::Recorder::new(false).ended_with(1)) as Box<dyn smelt_kmd::Transport>);
    let mut exec = smelt_platform::PvrExecutor::new(Box::new(make), dir.into(), Default::default(), region);
    (exec.hang_us, exec.total_us) = (u64::MAX, u64::MAX);
    let mut desc = Desc::new(Target { width: base.size.0, height: base.size.1, tiling: Tiling::Linear, format: Format::Bgra8 });
    desc.layout.image = ReplayKicker::target_va_for(base);
    ReplayKicker::new(std::sync::Arc::new(exec), desc, Default::default(), base)
}

fn run() -> Result<i32, (i32, String)> {
    let u = |e: String| (2, e);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (is_dry, paths): (Vec<&String>, Vec<&String>) = args.iter().partition(|a| *a == "--dry");
    let [pm4, job, display] = paths[..] else { return Err(u(USAGE.into())) };
    let (pm4, job) = (Path::new(pm4), Path::new(job));
    let mut base = IosBase::load_pm4(pm4).map_err(u)?;
    base.size = TARGET;
    let mut say = |l: String| println!("{l}");
    let make = || if is_dry.is_empty() { ReplayKicker::for_pm4(pm4, &base) } else { dry(pm4, &base) }.map_err(u);
    let first = Snapshot::load_tri(job).map_err(u)?;
    let known = uireplay::known(&mut make()?, &first, BGRA8, &mut say).ok_or_else(|| u("refused: not a job this kicker finished".into()))?;
    let before = if known.load { Some(std::fs::read(job.join("before.bgra")).map_err(|e| u(format!("before.bgra: {e}")))?) } else { None };
    let shown = uireplay::second(&mut make()?, &Snapshot::load_tri(Path::new(display)).map_err(u)?, &mut say).map_err(u)?;
    let bytes = shown.desc.layout.image_size;
    if bytes != uireplay::PAGES || shown.desc.target.row_pitch() as usize != uireplay::ROW { return Err(u(format!("refused: the last picture has {bytes:#x} bytes in rows of {}", shown.desc.target.row_pitch()))) }
    // The last one's target has the size of the dma-buf: the kernel maps one whole or not at all, and Vulkan may have made it larger than asked.
    let whole = |size: u64| { let mut d = shown.desc.clone(); d.layout.image_size = size; d };
    fn jobs<'a>(known: &'a uireplay::Known, first: &'a Snapshot, before: Option<&'a [u8]>, shown: &'a uireplay::Second, last: &'a Desc) -> Jobs<'a> {
        Jobs { first: (&known.desc, first, before), shown: (&shown.desc, &shown.job, shown.va), last }
    }
    println!("{BUSY} jobs before the last, 2 rounds: {} submits of ours, 10 of Vulkan's", 2 * (2 * BUSY + 2));
    if !is_dry.is_empty() {
        // The round itself, on the recorder: what can be refused is refused here. It takes any number for a file, and says that each has 1 MiB.
        let last = whole(0x10_0000);
        let exec = std::mem::ManuallyDrop::new(make()?.exec);
        let mut asked = 0;
        let ran = round(&exec, &jobs(&known, &first, before.as_deref(), &shown, &last), 99, &mut |exec, last| { asked += exec.ui_fence(last).is_ok() as u32; Ok(()) }).map_err(|e| u(format!("{e:?}")))?;
        println!("dry: nothing is sent; {} jobs at once, the last one's fence was there {asked} times", ran.len());
        return Ok(0);
    }
    #[cfg(not(target_os = "android"))]
    return Err(u("only --dry works here".into()));
    #[cfg(target_os = "android")]
    {
        use std::os::fd::AsRawFd as _;
        use vulkan::{Work, COPIES, OLD};
        let v = |e: String| (3, e);
        // Kept for good: the process ends after the test, and after an error nothing may be freed.
        let vk = std::mem::ManuallyDrop::new(vulkan::Vulkan::new(bytes, uireplay::BYTES / 4).map_err(v)?);
        let size = std::io::Seek::seek(&mut std::fs::File::from(vk.picture.try_clone().map_err(|e| (3, e.to_string()))?), std::io::SeekFrom::End(0)).map_err(|e| (3, format!("the size of Vulkan's dma-buf: {e}")))?;
        println!("the picture has {bytes:#x} bytes, Vulkan's dma-buf {size:#x}");
        if size < bytes || size % 0x1000 != 0 { return Err((3, "refused: that is not whole pages of at least the picture".into())) }
        let last = whole(size);
        let jobs = jobs(&known, &first, before.as_deref(), &shown, &last);
        let nothing = "RESULT: SAYS NOTHING: our last job was done before Vulkan could be asked";
        done_at(&vk.send(Work::Old, None).map_err(v)?).map_err(v)?;
        vk.idle().map_err(v)?;
        let mut alone = Vec::new();
        for _ in 0..3 {
            let s = vk.send(Work::Copies, None).map_err(v)?;
            alone.push((done_at(&s).map_err(v)? as i64 - s.at as i64) / 1000);
            vk.idle().map_err(v)?;
        }
        if let Some(i) = (0..COPIES * vk.words()).find(|i| vk.pixel(i / vk.words(), i % vk.words()) != OLD) { return Err((3, format!("Vulkan's own copy of its own word is wrong at {i}"))) }
        println!("Vulkan's {COPIES} copies alone, from the submit's return to the file: {alone:?} us");
        let alone = alone.into_iter().min().unwrap_or(0);
        println!("-- control: Vulkan is not told of our fence");
        let exec = std::mem::ManuallyDrop::new(make()?.exec);
        let Some(control) = chain(&exec, &jobs, &vk, false)? else { println!("{nothing}"); return Ok(6) };
        println!("-- fence: Vulkan's submit waits for our last 3D");
        let exec = std::mem::ManuallyDrop::new(make()?.exec);
        let Some(fenced) = chain(&exec, &jobs, &vk, true)? else { println!("{nothing}"); return Ok(6) };
        println!("alone {alone} us; Vulkan's file {} us after our last 3D without the fence, {} us with it", control.behind, fenced.behind);
        let (line, code) = match verdict(alone, control, fenced) {
            Shown::Waits => ("WAITS: the copies are our finished picture, and end after it by the time they take", 0),
            Shown::ContentAlone => ("WAITS BY CONTENT: the copies are our finished picture, but Vulkan's file was done before they can have been", 7),
            Shown::DoesNotWait => ("DOES NOT WAIT: a copy has pixels that are not our finished picture's", 5),
            Shown::Nothing => ("SAYS NOTHING: the control saw no old pixel, or the submit came too late", 6),
        };
        println!("RESULT: {line}");
        Ok(code)
    }
}

fn main() {
    let code = run().unwrap_or_else(|(c, e)| { eprintln!("vk_wait: {e}"); c });
    // Not a return: nothing of the GPU's is freed on the way out.
    std::process::exit(code);
}
