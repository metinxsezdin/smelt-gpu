// vk_long: does a queue of Vulkan's bear a long wait for a fence of ours, and does our kick wait for a fence of Vulkan's? Run on the phone only with iOS shut down. After vk_wait (vkw3).
//
//   vk_long [--dry] [--30ms] PM4DIR DISPLAYDIR
//   vk_long --clock
//
// `--clock`: a look at the GPU's clock (`uiclock`) and how long Vulkan's copies take at it, about ten seconds. NOTHING of ours is sent, no job of ours is even made.
//
// Three memories: S, which our recorded display job samples, and T, which it draws into, both dma-bufs made for this test, and one the CPU reads. Two pictures, `old` and `new`, differ in every
// pixel. First our job is drawn from each while nothing else runs: what comes of `old` and of `new` is known then, and how long it takes. A round of N ms:
//   S holds `old`, T one word. Vulkan's SECOND queue copies its own memory to and fro for N ms, in submits of a few ms each (a hang was reset after 58), and as its very last act copies `new` into S.
//   Our job goes to the kernel to begin when that is done: the kick returns at once, the GPU does the waiting. It is step B's mechanism.
//   Vulkan's FIRST queue gets a submit that waits for our job's fence and copies T for the CPU. So that queue stands for N ms: step A's question.
//   Then each queue gets three ordinary submits.
// The rule, fixed before the run. A round is good if all of it holds:
//   a  our job began after the long work: its TA ended after that, though the work was still open for longer than our TA takes when the kick returned; and T was drawn from `new`, every pixel;
//   b  the first queue's submit ended after our 3D, and copied T finished: every pixel as drawn from `new`;
//   c  the ordinary submits on both queues end without an error, each in its usual time (three times that, or 2 ms more);
//   d  no call of Vulkan's fails, and no fence ends with an error. The kernel's log is looked at from outside (vkl.sh); this program cannot vouch for it.
// vkl1 (2026-12-24) ended in the first round: our 3D came 5.8 ms after our TA, not 0.3 to 0.5, past the executor's 5 ms from the end of what it
// waited for. That limit stays; `--30ms` makes it 30, for this tool alone and only on the user's word (Vulkan shares the GPU; real hangs took 55 to 70). A job past it ends the program and nothing
// more is sent, but what is already there is read: the times of all submits, and the first queue's copy of T, which answer (a) and (b) for that round. And the first round is done twice: first
// with the first queue's submit sent only when our job is over (a control: that queue does not stand), then as it is meant. If only the second is slow, that submit is what our 3D waits behind.
// vkl2 (2026-12-24) ended before any round: a job of ours that waited for nothing had its 3D 6 ms after its TA. Why is not known. vkl3 waited for Vulkan's copies to be as short as their shortest
// and waited in vain; clock1: at one and the same clock (396 MHz, which never moved) copies take 351 to 2,050 us, so they are no gauge of anything.
// The bar, written before the run that uses it. The gauge is a PASS of Vulkan's into 780x1740 (a clear and a rectangle over half of it): it needs the same part of the GPU as our 3D. One every 5 ms.
// Nothing of ours is sent before two seconds in a row have gone by in which no such pass took 2 ms longer than the shortest there was. The 2 ms are not from any measured spread but from
// our limit: a job of ours has 5 ms and takes 1.3 alone, so what keeps the GPU for less does it no harm. After 30 s without such two seconds the program says so, and nothing of ours is sent.
// It shows what was, not what comes. Two quiet seconds say nothing of somebody who holds the GPU every five or ten: the late passes are listed with their moments and the times between them. And
// a job of ours that is late after a quiet gauge shows that this gauge is not the right one either; that is then what the run found.
// vkl4 (2026-12-24): NOT QUIET, by the gauge's own fault: it counted from the return of the call, one pass came out as -2,589 us, and against that shortest one every other was late. Read with that in
// mind its list says: 88 passes of 2 to 10 ms in the first 5.3 s, while the lock screen that the run's own preparation had woken was lit, and none in the 24 s after. It counts from before the call
// now, and the run waits for a dark screen first (dark.sh).
// Rounds of about 5, 20 and 66 ms, each only after a good one, each as long as the speed of the one before says. How long the first queue really stood is measured, and a round counts only from
// 3, 14 and 60 ms on: less says nothing about 60. The first that is not good ends the program, and nothing is freed. No retry.
//
// Exit: 0 all three good; 5 a round was not (its points are named); 6 says nothing: the long work was over too early, or the queue stood too short; 2 usage or refused (nothing sent); 3 refused or an error; 4 our job hung; 7 our job ended past our limit, (a) and (b) are said; 8 the GPU was never quiet, nothing of ours was sent.

use smelt_cmd::desc::{Desc, Format, Target, Tiling};
use smelt_cmd::snap::Snapshot;
use smelt_platform::iosgpu::{IosBase, ReplayKicker};
use smelt_platform::uiclock;
use smelt_platform::uifence::{self, Wait};
use smelt_platform::uipass::{ROOM, TARGET};
use smelt_platform::uireplay;
use smelt_platform::uisession::{Beside, Job, Settings};
use smelt_platform::{ExecError, HostRegion, PvrExecutor};
use std::path::Path;
use std::sync::Arc;

const USAGE: &str = "vk_long [--dry] [--30ms] PM4DIR DISPLAYDIR, or vk_long --clock";
/// What a round aims at, and how long the first queue must really have stood for it to count; 0: the control, where it does not.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const ROUNDS_MS: [(i64, i64); 4] = [(5, 0), (5, 3), (20, 14), (66, 60)];
/// `--30ms`: how long a job of ours may take from the end of what it waited for, in microseconds.
const LIMIT_US: u64 = 30_000;
/// So much longer than our TA takes the long work must have been open when our kick returned, in microseconds.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const OPEN_US: i64 = 300;

/// What a round gave, times in microseconds.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Clone, Debug, PartialEq)]
struct Round {
    /// The long work's end after our kick returned; our TA's end after that end; the first queue's end after our 3D's.
    open: i64,
    began: i64,
    after: i64,
    /// How long the first queue stood: from its submit's return to that submit's end; and how long it had to.
    stood: i64,
    wanted: i64,
    /// Pixels of the copy of T as drawn from `new`, from `old`, and neither.
    new: usize,
    old: usize,
    other: usize,
    /// The ordinary submits: how long each took, and its queue's usual time.
    usual: Vec<(i64, i64)>,
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Clone, Debug, PartialEq, Eq)]
enum Shown { Good, Not(Vec<&'static str>), Nothing }

/// `ta`: how long our TA takes from the kick when it waits for nothing.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn verdict(ta: i64, r: &Round) -> Shown {
    let mut bad = Vec::new();
    // What is wrong is so whatever was open.
    if r.began < 0 || r.old > 0 { bad.push("a: our job did not wait for Vulkan's work") }
    if r.after < 0 || r.other > 0 || r.new == 0 && r.old == 0 { bad.push("b: Vulkan's first queue did not wait for our job") }
    if r.usual.iter().any(|&(t, usual)| t > (3 * usual).max(usual + 2000)) { bad.push("c: an ordinary submit afterwards took too long") }
    if !bad.is_empty() { return Shown::Not(bad) }
    if r.open < ta + OPEN_US || r.stood < r.wanted { Shown::Nothing } else { Shown::Good }
}

/// One copy or group of copies: the pause before it in milliseconds, how many copies, how long they took in microseconds, and the clock in MHz read before and after.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
type Copied = (u64, usize, i64, Option<u32>, Option<u32>);

/// The times of each (copies, pause, clock), where the clock was the same before and after: how many, the shortest, the middle, the longest. The others stand under no clock.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn by_clock(all: &[Copied]) -> Vec<String> {
    let mut of: std::collections::BTreeMap<(usize, u64, Option<u32>), Vec<i64>> = Default::default();
    for c in all { of.entry((c.1, c.0, if c.3 == c.4 { c.3 } else { None })).or_default().push(c.2) }
    of.into_iter().map(|((copies, pause, mhz), mut t)| {
        t.sort();
        format!("{copies} copies after {pause} ms at {}: {} times, {} / {} / {} us", mhz.map_or("a changing clock".into(), |m| format!("{m} MHz")), t.len(), t[0], t[t.len() / 2], t[t.len() - 1])
    }).collect()
}

/// The passes that were late against the shortest of all, and the milliseconds from each to the next.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn late(all: &[(u64, i64)]) -> (Vec<(u64, i64)>, Vec<u64>) {
    let least = all.iter().map(|a| a.1).min().unwrap_or(0);
    let v: Vec<_> = all.iter().filter(|a| a.1 >= least + LATE_US).copied().collect();
    let between = v.windows(2).map(|w| w[1].0 - w[0].0).collect();
    (v, between)
}

/// What Vulkan's passes took: (when it was over, in ms, how long it took in us). Quiet: two seconds in a row up to the last, none of them [`LATE_US`] longer than the shortest of all.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn quiet(all: &[(u64, i64)]) -> bool {
    let (Some(first), Some(last), Some(least)) = (all.first(), all.last(), all.iter().map(|a| a.1).min()) else { return false };
    let since = all.iter().rev().find(|a| a.1 >= least + LATE_US).map_or(first.0, |a| a.0);
    last.0 >= since + QUIET_MS
}
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const LATE_US: i64 = 2000;
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const QUIET_MS: u64 = 2000;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn times_stand_under_the_clock_they_were_taken_at() {
        let all = [(500, 1, 1500, Some(396), Some(396)), (0, 1, 600, Some(1094), Some(1094)), (500, 1, 1100, Some(396), Some(396)), (500, 1, 900, Some(396), Some(640)), (500, 1, 1300, Some(396), Some(396))];
        assert_eq!(by_clock(&all), ["1 copies after 0 ms at 1094 MHz: 1 times, 600 / 600 / 600 us", "1 copies after 500 ms at a changing clock: 1 times, 900 / 900 / 900 us",
            "1 copies after 500 ms at 396 MHz: 3 times, 1100 / 1300 / 1500 us"]);
    }
    #[test]
    fn quiet_is_two_seconds_without_a_late_pass() {
        let every = |n: u64, t: i64| (0..=n).map(|i| (100 + 10 * i, t)).collect::<Vec<_>>();
        assert!(!quiet(&[]) && !quiet(&every(199, 700)) && quiet(&every(200, 700)));
        let with = |at: usize, t: i64| { let mut v = every(200, 700); v[at].1 = t; quiet(&v) };
        assert!(with(100, 2699) && !with(100, 2700) && !with(200, 2700) && with(0, 2700));
        // One that is short makes the ones before it late.
        assert!(!quiet(&[every(200, 2700), vec![(2110, 700)]].concat()));
        assert_eq!(late(&[(5, 700), (10, 2700), (20, 2699), (1010, 9000), (1020, 700), (2510, 3000)]), (vec![(10, 2700), (1010, 9000), (2510, 3000)], vec![1000, 1500]));
        assert_eq!(late(&[]), (vec![], vec![]));
        // Seen two seconds after the last late one.
        let mut v = every(400, 700);
        v[200].1 = 9000;
        assert!(quiet(&v) && !quiet(&v[..400]));
    }
    #[test]
    fn every_point_of_the_rule_counts_and_a_short_wait_says_nothing() {
        let good = Round { open: 5000, began: 40, after: 300, stood: 61_000, wanted: 60_000, new: 100, old: 0, other: 0, usual: vec![(200, 150), (2100, 150)] };
        let of = |f: &dyn Fn(&mut Round)| { let mut r = good.clone(); f(&mut r); match verdict(900, &r) { Shown::Not(v) => v.iter().map(|x| &x[..1]).collect::<String>(), x => format!("{x:?}") } };
        assert_eq!(of(&|_| ()), "Good");
        assert_eq!([of(&|r| r.began = -1), of(&|r| (r.new, r.old) = (99, 1))], ["a", "a"]);
        assert_eq!([of(&|r| r.after = -1), of(&|r| (r.new, r.other) = (99, 1)), of(&|r| r.new = 0)], ["b", "b", "b"]);
        assert_eq!([of(&|r| r.usual[1].0 = 2151), of(&|r| r.usual[0] = (9000, 3000)), of(&|r| r.usual[0] = (9001, 3000))], ["c", "Good", "c"]);
        assert_eq!([of(&|r| r.open = 1200), of(&|r| r.open = 1199), of(&|r| (r.open, r.began) = (0, -1))], ["Good", "Nothing", "a"]);
        assert_eq!([of(&|r| r.stood = 60_000), of(&|r| r.stood = 59_999), of(&|r| (r.stood, r.after) = (25_000, -1))], ["Good", "Nothing", "b"]);
    }
}

#[cfg(target_os = "android")]
mod vulkan {
    use ash::{ext, khr, vk};
    use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};

    /// What T holds before our job.
    pub const WORD: u32 = 0x1357_9bdf;

    fn e(what: &'static str) -> impl Fn(vk::Result) -> String { move |r| format!("{what}: {r:?}") }

    const SIDES: (u32, u32) = (780, 1740);
    const COLOUR: vk::ImageSubresourceRange = vk::ImageSubresourceRange { aspect_mask: vk::ImageAspectFlags::COLOR, base_mip_level: 0, level_count: 1, base_array_layer: 0, layer_count: 1 };

    /// A submit made ready: nothing but the call is left.
    #[derive(Clone, Copy)]
    pub struct Ready { queue: usize, command: vk::CommandBuffer, fence: vk::Fence, semaphore: vk::Semaphore }
    /// A submit: when it returned, when its fence's file was there, and that; None: it was done by then.
    pub struct Sent { pub from: u64, pub at: u64, pub asked: u64, pub file: Option<OwnedFd>, of: Ready }

    /// Memory of a test: made, bound, never freed.
    pub struct Memory { buffer: vk::Buffer, map: *mut u32 }

    pub struct Vulkan {
        _entry: ash::Entry,
        _instance: ash::Instance,
        device: ash::Device,
        /// Each with its family's pool.
        queues: [(vk::Queue, vk::CommandPool); 2],
        /// The family to hand memory from and to; IGNORED where the two queues are of two.
        family: u32,
        semaphore_fd: khr::external_semaphore_fd::Device,
        fence_fd: khr::external_fence_fd::Device,
        pub sampled: (Memory, OwnedFd),
        pub target: (Memory, OwnedFd),
        /// `old`, `new` and the copy of T, for the CPU.
        seen: Memory,
        /// What the long work copies between.
        idle: [Memory; 2],
        /// What the gauge draws into.
        image: (vk::Image, vk::ImageView),
        bytes: u64,
    }

    impl Vulkan {
        /// Everything of `bytes`. Nothing is destroyed: the process ends after the test.
        pub fn new(bytes: u64) -> Result<Vulkan, String> {
            let dmabuf = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;
            // SAFETY: the system's own loader; every object below is made of live ones, with the structures its call names.
            unsafe {
                let entry = ash::Entry::load().map_err(|x| format!("libvulkan: {x}"))?;
                let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_3);
                let instance = entry.create_instance(&vk::InstanceCreateInfo::default().application_info(&app), None).map_err(e("vkCreateInstance"))?;
                let physical = *instance.enumerate_physical_devices().map_err(e("devices"))?.first().ok_or("no device")?;
                let families = instance.get_physical_device_queue_family_properties(physical);
                println!("queue families: {:?}", families.iter().map(|f| (f.queue_count, format!("{:#x}", f.queue_flags.as_raw()))).collect::<Vec<_>>());
                let copies = |f: &vk::QueueFamilyProperties| f.queue_flags.intersects(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE | vk::QueueFlags::TRANSFER);
                let first = families.iter().position(|f| f.queue_flags.contains(vk::QueueFlags::GRAPHICS)).ok_or("no graphics queue")? as u32;
                let (second, index) = if families[first as usize].queue_count > 1 { (first, 1) } else {
                    ((0..families.len()).find(|&i| i as u32 != first && families[i].queue_count > 0 && copies(&families[i])).ok_or("refused: Vulkan has one queue here")? as u32, 0)
                };
                println!("first queue: family {first}, 0; second: family {second}, {index}");
                let both = [1.0, 1.0];
                let infos: Vec<_> = if first == second { vec![vk::DeviceQueueCreateInfo::default().queue_family_index(first).queue_priorities(&both)] }
                    else { [first, second].map(|f| vk::DeviceQueueCreateInfo::default().queue_family_index(f).queue_priorities(&both[..1])).into() };
                let names = [khr::external_semaphore_fd::NAME, khr::external_fence_fd::NAME, khr::external_memory_fd::NAME, ext::external_memory_dma_buf::NAME, ext::queue_family_foreign::NAME].map(|n| n.as_ptr());
                let device = instance.create_device(physical, &vk::DeviceCreateInfo::default().queue_create_infos(&infos).enabled_extension_names(&names).push_next(&mut vk::PhysicalDeviceDynamicRenderingFeatures::default().dynamic_rendering(true)), None).map_err(e("vkCreateDevice"))?;
                let types = instance.get_physical_device_memory_properties(physical);
                let kind = |bits: u32, flags: vk::MemoryPropertyFlags| (0..types.memory_type_count).find(|&i| bits & 1 << i != 0 && types.memory_types[i as usize].property_flags.contains(flags)).ok_or(format!("no memory type of {bits:#x} with {:#x}", flags.as_raw()));
                let fams = [first, second];
                let shared = |i: vk::BufferCreateInfo<'static>| if first == second { i } else { i.sharing_mode(vk::SharingMode::CONCURRENT) };
                let usage = vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST;
                let local = vk::MemoryPropertyFlags::DEVICE_LOCAL;
                let fds = khr::external_memory_fd::Device::new(&instance, &device);
                let exported = || -> Result<(Memory, OwnedFd), String> {
                    let mut external = vk::ExternalMemoryBufferCreateInfo::default().handle_types(dmabuf);
                    let mut info = shared(vk::BufferCreateInfo::default().size(bytes).usage(usage));
                    if first != second { info = info.queue_family_indices(&fams) }
                    let buffer = device.create_buffer(&info.push_next(&mut external), None).map_err(e("vkCreateBuffer, shared"))?;
                    let needs = device.get_buffer_memory_requirements(buffer);
                    let mut export = vk::ExportMemoryAllocateInfo::default().handle_types(dmabuf);
                    let mut own = vk::MemoryDedicatedAllocateInfo::default().buffer(buffer);
                    let memory = device.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(needs.size).memory_type_index(kind(needs.memory_type_bits, local)?).push_next(&mut export).push_next(&mut own), None).map_err(e("vkAllocateMemory, shared"))?;
                    device.bind_buffer_memory(buffer, memory, 0).map_err(e("vkBindBufferMemory, shared"))?;
                    let fd = fds.get_memory_fd(&vk::MemoryGetFdInfoKHR::default().memory(memory).handle_type(dmabuf)).map_err(e("vkGetMemoryFdKHR"))?;
                    Ok((Memory { buffer, map: std::ptr::null_mut() }, OwnedFd::from_raw_fd(fd)))
                };
                let plain = |size: u64, flags: vk::MemoryPropertyFlags, mapped: bool| -> Result<Memory, String> {
                    let mut info = shared(vk::BufferCreateInfo::default().size(size).usage(usage));
                    if first != second { info = info.queue_family_indices(&fams) }
                    let buffer = device.create_buffer(&info, None).map_err(e("vkCreateBuffer"))?;
                    let needs = device.get_buffer_memory_requirements(buffer);
                    let memory = device.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(needs.size).memory_type_index(kind(needs.memory_type_bits, flags)?), None).map_err(e("vkAllocateMemory"))?;
                    device.bind_buffer_memory(buffer, memory, 0).map_err(e("vkBindBufferMemory"))?;
                    let map = if mapped { device.map_memory(memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()).map_err(e("vkMapMemory"))? as *mut u32 } else { std::ptr::null_mut() };
                    Ok(Memory { buffer, map })
                };
                let pool = |family: u32| device.create_command_pool(&vk::CommandPoolCreateInfo::default().queue_family_index(family), None).map_err(e("vkCreateCommandPool"));
                let queues = [(device.get_device_queue(first, 0), pool(first)?), (device.get_device_queue(second, index), pool(second)?)];
                let coherent = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
                let (sampled, target, seen, idle) = (exported()?, exported()?, plain(3 * bytes, coherent, true)?, [plain(bytes, local, false)?, plain(bytes, local, false)?]);
                let image = device.create_image(&vk::ImageCreateInfo::default().image_type(vk::ImageType::TYPE_2D).format(vk::Format::B8G8R8A8_UNORM).extent(vk::Extent3D { width: SIDES.0, height: SIDES.1, depth: 1 })
                    .mip_levels(1).array_layers(1).samples(vk::SampleCountFlags::TYPE_1).usage(vk::ImageUsageFlags::COLOR_ATTACHMENT), None).map_err(e("vkCreateImage"))?;
                let needs = device.get_image_memory_requirements(image);
                let memory = device.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(needs.size).memory_type_index(kind(needs.memory_type_bits, local)?), None).map_err(e("vkAllocateMemory, image"))?;
                device.bind_image_memory(image, memory, 0).map_err(e("vkBindImageMemory"))?;
                let view = device.create_image_view(&vk::ImageViewCreateInfo::default().image(image).view_type(vk::ImageViewType::TYPE_2D).format(vk::Format::B8G8R8A8_UNORM).subresource_range(COLOUR), None).map_err(e("vkCreateImageView"))?;
                Ok(Vulkan {
                    image: (image, view),
                    semaphore_fd: khr::external_semaphore_fd::Device::new(&instance, &device), fence_fd: khr::external_fence_fd::Device::new(&instance, &device),
                    _entry: entry, _instance: instance, queues, family: if first == second { first } else { vk::QUEUE_FAMILY_IGNORED }, sampled, target, seen, idle, device, bytes,
                })
            }
        }

        /// Word `i` of place `k` of what the CPU sees.
        pub fn word(&self, k: usize, i: usize) -> u32 {
            assert!(k < 3 && i < self.bytes as usize / 4);
            // SAFETY: inside the mapping, which stays.
            unsafe { self.seen.map.add(k * self.bytes as usize / 4 + i).read_volatile() }
        }
        pub fn put(&self, k: usize, i: usize, w: u32) {
            assert!(k < 3 && i < self.bytes as usize / 4);
            // SAFETY: as above; no submission that reads it is on its way.
            unsafe { self.seen.map.add(k * self.bytes as usize / 4 + i).write_volatile(w) }
        }

        /// A submit for `queue`, recorded by `record`, with a fence whose file can be had and a semaphore of its own.
        fn ready(&self, queue: usize, record: impl FnOnce(&ash::Device, vk::CommandBuffer)) -> Result<Ready, String> {
            // SAFETY: live objects; the command buffer is recorded here and sent once.
            unsafe {
                let command = self.device.allocate_command_buffers(&vk::CommandBufferAllocateInfo::default().command_pool(self.queues[queue].1).command_buffer_count(1)).map_err(e("vkAllocateCommandBuffers"))?[0];
                self.device.begin_command_buffer(command, &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT)).map_err(e("vkBeginCommandBuffer"))?;
                record(&self.device, command);
                self.device.end_command_buffer(command).map_err(e("vkEndCommandBuffer"))?;
                let mut export = vk::ExportFenceCreateInfo::default().handle_types(vk::ExternalFenceHandleTypeFlags::SYNC_FD);
                let fence = self.device.create_fence(&vk::FenceCreateInfo::default().push_next(&mut export), None).map_err(e("vkCreateFence"))?;
                let semaphore = self.device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None).map_err(e("vkCreateSemaphore"))?;
                Ok(Ready { queue, command, fence, semaphore })
            }
        }

        /// A picture's memory from the other driver, or back to it.
        fn hand(&self, d: &ash::Device, c: vk::CommandBuffer, buffer: vk::Buffer, back: bool) {
            let (all, none, every) = (vk::PipelineStageFlags::ALL_COMMANDS, vk::AccessFlags::empty(), vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE);
            let (from, to, a, b) = if back { (self.family, vk::QUEUE_FAMILY_FOREIGN_EXT, every, none) } else { (vk::QUEUE_FAMILY_FOREIGN_EXT, self.family, none, every) };
            let barrier = [vk::BufferMemoryBarrier::default().buffer(buffer).size(vk::WHOLE_SIZE).src_queue_family_index(from).dst_queue_family_index(to).src_access_mask(a).dst_access_mask(b)];
            // SAFETY: recorded outside any rendering, on live objects.
            unsafe { d.cmd_pipeline_barrier(c, all, all, vk::DependencyFlags::empty(), &[], &barrier, &[]) }
        }

        fn wall(d: &ash::Device, c: vk::CommandBuffer, host: bool) {
            let every = vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE;
            let (to, b) = if host { (vk::PipelineStageFlags::HOST, vk::AccessFlags::HOST_READ) } else { (vk::PipelineStageFlags::ALL_COMMANDS, every) };
            // SAFETY: as above.
            unsafe { d.cmd_pipeline_barrier(c, vk::PipelineStageFlags::ALL_COMMANDS, to, vk::DependencyFlags::empty(), &[vk::MemoryBarrier::default().src_access_mask(every).dst_access_mask(b)], &[], &[]) }
        }

        fn copy(&self, d: &ash::Device, c: vk::CommandBuffer, (a, from): (vk::Buffer, u64), (b, to): (vk::Buffer, u64)) {
            // SAFETY: as above; both hold the bytes.
            unsafe { d.cmd_copy_buffer(c, a, b, &[vk::BufferCopy::default().src_offset(from).dst_offset(to).size(self.bytes)]) }
        }

        /// Picture `k` into S, T all one word.
        pub fn reset(&self, k: usize) -> Result<Ready, String> {
            let (s, t) = (self.sampled.0.buffer, self.target.0.buffer);
            self.ready(0, |d, c| {
                for b in [s, t] { self.hand(d, c, b, false) }
                self.copy(d, c, (self.seen.buffer, k as u64 * self.bytes), (s, 0));
                // SAFETY: as in `copy`.
                unsafe { d.cmd_fill_buffer(c, t, 0, vk::WHOLE_SIZE, WORD) };
                for b in [s, t] { self.hand(d, c, b, true) }
            })
        }

        /// T for the CPU, on the first queue.
        pub fn take(&self) -> Result<Ready, String> {
            self.ready(0, |d, c| {
                self.hand(d, c, self.target.0.buffer, false);
                self.copy(d, c, (self.target.0.buffer, 0), (self.seen.buffer, 2 * self.bytes));
                Self::wall(d, c, true);
                self.hand(d, c, self.target.0.buffer, true);
            })
        }

        /// `n` copies on the second queue, one after the other; with `last`, picture `new` into S behind them.
        pub fn busy(&self, n: usize, last: bool) -> Result<Ready, String> {
            self.ready(1, |d, c| {
                for i in 0..n {
                    self.copy(d, c, (self.idle[i % 2].buffer, 0), (self.idle[(i + 1) % 2].buffer, 0));
                    Self::wall(d, c, false);
                }
                if last {
                    self.hand(d, c, self.sampled.0.buffer, false);
                    self.copy(d, c, (self.seen.buffer, self.bytes), (self.sampled.0.buffer, 0));
                    self.hand(d, c, self.sampled.0.buffer, true);
                }
            })
        }

        /// An ordinary small submit: one copy.
        pub fn ordinary(&self, queue: usize) -> Result<Ready, String> {
            self.ready(queue, |d, c| self.copy(d, c, (self.idle[queue].buffer, 0), (self.idle[1 - queue].buffer, 0)))
        }

        /// The gauge: a pass on the first queue, cleared, stored, and a rectangle over its upper half.
        pub fn pass(&self) -> Result<Ready, String> {
            self.ready(0, |d, c| {
                let whole = vk::Rect2D { offset: vk::Offset2D::default(), extent: vk::Extent2D { width: SIDES.0, height: SIDES.1 } };
                let half = vk::Rect2D { offset: vk::Offset2D::default(), extent: vk::Extent2D { width: SIDES.0, height: SIDES.1 / 2 } };
                let colour = |x: f32| vk::ClearValue { color: vk::ClearColorValue { float32: [x; 4] } };
                let to = [vk::ImageMemoryBarrier::default().image(self.image.0).subresource_range(COLOUR).new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL).dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED).dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)];
                let into = [vk::RenderingAttachmentInfo::default().image_view(self.image.1).image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL).load_op(vk::AttachmentLoadOp::CLEAR)
                    .store_op(vk::AttachmentStoreOp::STORE).clear_value(colour(0.25))];
                let stage = vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT;
                // SAFETY: recorded on live objects; what the image had is not kept.
                unsafe {
                    d.cmd_pipeline_barrier(c, stage, stage, vk::DependencyFlags::empty(), &[], &[], &to);
                    d.cmd_begin_rendering(c, &vk::RenderingInfo::default().render_area(whole).layer_count(1).color_attachments(&into));
                    d.cmd_clear_attachments(c, &[vk::ClearAttachment { aspect_mask: vk::ImageAspectFlags::COLOR, color_attachment: 0, clear_value: colour(0.75) }],
                        &[vk::ClearRect { rect: half, base_array_layer: 0, layer_count: 1 }]);
                    d.cmd_end_rendering(c);
                }
            })
        }

        /// After [`idle`](Self::idle): what `s` was made of goes.
        pub fn free(&self, s: Sent) {
            // SAFETY: the queues are idle, so nothing uses these any more, and `s` is the last to name them.
            unsafe {
                self.device.free_command_buffers(self.queues[s.of.queue].1, &[s.of.command]);
                self.device.destroy_fence(s.of.fence, None);
                self.device.destroy_semaphore(s.of.semaphore, None);
            }
        }

        /// Sends it, behind `after` if there is one. Nothing is waited for.
        /// `from` and `at`: just before the call that sends it, and after it. What a submit took counts from `from`: the call may take milliseconds, and the GPU be done before it returns (vkl4: -2,589 us).
        pub fn send(&self, r: Ready, after: Option<OwnedFd>) -> Result<Sent, String> {
            let (waits, stages, commands) = ([r.semaphore], [vk::PipelineStageFlags::ALL_COMMANDS], [r.command]);
            let mut submit = vk::SubmitInfo::default().command_buffers(&commands);
            // SAFETY: all of `r` is sent this once; a successful import owns the file; the semaphore's temporary payload is waited for once, by this submit; SYNC_FD's export takes the
            // fence's payload.
            unsafe {
                if let Some(file) = after {
                    let info = vk::ImportSemaphoreFdInfoKHR::default().semaphore(r.semaphore).flags(vk::SemaphoreImportFlags::TEMPORARY).handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD).fd(file.as_raw_fd());
                    self.semaphore_fd.import_semaphore_fd(&info).map_err(e("vkImportSemaphoreFdKHR"))?;
                    let _ = file.into_raw_fd();
                    submit = submit.wait_semaphores(&waits).wait_dst_stage_mask(&stages);
                }
                let from = smelt_kmd::transport::monotonic_ns();
                self.device.queue_submit(self.queues[r.queue].0, &[submit], r.fence).map_err(e("vkQueueSubmit"))?;
                let at = smelt_kmd::transport::monotonic_ns();
                let fd = self.fence_fd.get_fence_fd(&vk::FenceGetFdInfoKHR::default().fence(r.fence).handle_type(vk::ExternalFenceHandleTypeFlags::SYNC_FD)).map_err(e("vkGetFenceFdKHR"))?;
                // -1 is the specification's word for "done already".
                Ok(Sent { from, at, asked: smelt_kmd::transport::monotonic_ns(), file: (fd >= 0).then(|| OwnedFd::from_raw_fd(fd)), of: r })
            }
        }

        /// Until Vulkan itself says that all work of both queues is done.
        pub fn idle(&self) -> Result<(), String> {
            // SAFETY: the device is used by this thread alone.
            unsafe { self.device.device_wait_idle() }.map_err(|r| format!("vkDeviceWaitIdle: {r:?}"))
        }
    }
}

/// When a submit of Vulkan's was done, by the kernel (CLOCK_MONOTONIC, ns), or the latest it can have been. It is waited for at most a second.
#[cfg(target_os = "android")]
fn done_at(kernel: &smelt_kmd::transport::Ioctl, sent: &vulkan::Sent) -> Result<u64, String> {
    use smelt_kmd::Transport as _;
    use std::os::fd::AsRawFd as _;
    let Some(file) = &sent.file else { return Ok(sent.asked) };
    match kernel.poll(file.as_raw_fd(), 1000) {
        Ok(true) => {}
        r => return Err(format!("Vulkan's fence: {r:?} after a second")),
    }
    match kernel.status(file.as_raw_fd()) {
        Some(1) => kernel.signalled_at(file.as_raw_fd()).ok_or_else(|| "no time of Vulkan's fence".into()),
        s => Err(format!("Vulkan's fence ended with {s:?}")),
    }
}

/// Our job: the display's recorded one, sampling the dma-buf `from` at `va`, drawing into `into`.
struct Ours<'a> { desc: &'a Desc, snap: &'a Snapshot, from: [(u64, Arc<HostRegion>); 1], into: i32 }

impl Ours<'_> {
    fn lay(&self, exec: &PvrExecutor) -> Result<u64, ExecError> {
        exec.ui_lay(&Job { desc: self.desc, snap: self.snap, fill: None, before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false,
            beside: Beside { textures: &self.from, into: Some(self.into), ..Default::default() } })
    }
}

/// A picture in a dma-buf, whole, for the session to map.
fn picture(id: u64, fd: i32, size: u64) -> Arc<HostRegion> {
    Arc::new(HostRegion::of_dmabuf(reims_vgpu_vulkan::offload::LateDmaBuf { id, fd, offset: 0, size }, size as usize, ()))
}

fn session(exec: &PvrExecutor) -> Result<(), ExecError> {
    exec.ui_with(Settings { slots: 2, ..uifence::settings(Wait::Gpu) });
    exec.ui_let_kicks_wait_for_others()
}

/// A kicker with no GPU behind it, as in ui_fence.
fn dry(dir: &Path, base: &IosBase) -> Result<ReplayKicker, String> {
    let p = Box::leak(vec![0u64; ROOM / 8 + 1024].into_boxed_slice()).as_mut_ptr() as usize;
    // SAFETY: leaked, so it lives as long as the process; ROOM bytes from the first page on lie in it.
    let region = unsafe { HostRegion::new((p.next_multiple_of(4096)) as *mut u8, ROOM, None) };
    let make = || Ok(Box::new(smelt_kmd::Recorder::new(false).ended_with(1)) as Box<dyn smelt_kmd::Transport>);
    let mut exec = PvrExecutor::new(Box::new(make), dir.into(), Default::default(), region);
    (exec.hang_us, exec.total_us) = (u64::MAX, u64::MAX);
    let mut desc = Desc::new(Target { width: base.size.0, height: base.size.1, tiling: Tiling::Linear, format: Format::Bgra8 });
    desc.layout.image = ReplayKicker::target_va_for(base);
    ReplayKicker::new(Arc::new(exec), desc, Default::default(), base)
}

/// `--clock`: Vulkan's copies alone, with the clock. Nothing of ours.
#[cfg(target_os = "android")]
fn look_at_the_clock() -> Result<i32, (i32, String)> {
    let v = |e: String| (3, e);
    let kernel = smelt_kmd::transport::Ioctl::open().map_err(|e| (3, format!("the kernel driver: errno {e}")))?;
    let vk = std::mem::ManuallyDrop::new(vulkan::Vulkan::new(uireplay::PAGES).map_err(v)?);
    let (mut all, began) = (Vec::<Copied>::new(), std::time::Instant::now());
    // The clock is read outside what is timed: before the submit is even made, and after its end is known.
    let mut copied = |pause: u64, copies: usize| -> Result<Copied, String> {
        std::thread::sleep(std::time::Duration::from_millis(pause));
        let before = uiclock::now();
        let s = vk.send(if copies == 1 { vk.ordinary(0)? } else { vk.busy(copies, false)? }, None)?;
        let us = (done_at(&kernel, &s)? as i64 - s.from as i64) / 1000;
        let c = (pause, copies, us, before, uiclock::now());
        vk.idle()?;
        all.push(c);
        Ok(c)
    };
    let say = |what: &str, c: &[Copied]| println!("{} ms, {what}: {:?}", began.elapsed().as_millis(), c.iter().map(|c| (c.2, c.3.unwrap_or(0), c.4.unwrap_or(0))).collect::<Vec<_>>());
    println!("the clock at the start: {:?} MHz; below: (time in us, MHz before, MHz after)", uiclock::now());
    let c = (0..10).map(|_| copied(500, 1)).collect::<Result<Vec<_>, _>>().map_err(v)?;
    say("one copy every half second", &c);
    for (copies, ms) in [(1, 1500), (8, 1500)] {
        let (from, mut c) = (std::time::Instant::now(), Vec::new());
        while from.elapsed().as_millis() < ms { c.push(copied(0, copies).map_err(v)?) }
        // The first ones, then every so many: how the clock rises.
        let every = (c.len() / 30).max(1);
        say(&format!("{copies} copies at a time, back to back, {} times, the first 20", c.len()), &c[..c.len().min(20)]);
        say(&format!("and every {every}th"), &c.iter().step_by(every).copied().collect::<Vec<_>>());
        let falls = [1, 2, 5, 10, 20, 50, 100, 200, 500].map(|p| copied(p, 1));
        say("one copy after 1, 2, 5, 10, 20, 50, 100, 200, 500 ms", &falls.into_iter().collect::<Result<Vec<_>, _>>().map_err(v)?);
    }
    by_clock(&all).iter().for_each(|l| println!("{l}"));
    println!("RESULT: LOOKED at the clock: {} submits of Vulkan's, none of ours", all.len());
    Ok(0)
}

#[cfg(target_os = "android")]
fn rounds(exec: &PvrExecutor, desc: &Desc, snap: &Snapshot, va: u64) -> Result<i32, (i32, String)> {
    use smelt_kmd::Transport as _;
    use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
    let v = |e: String| (3, e);
    let ours = |e: ExecError| (if matches!(e, ExecError::Hang { .. }) { 4 } else { 3 }, format!("our job: {e:?}"));
    let words = uireplay::BYTES / 4;
    let kernel = smelt_kmd::transport::Ioctl::open().map_err(|e| (3, format!("the kernel driver: errno {e}")))?;
    // Kept for good: the process ends after the test, and after an error nothing may be freed.
    let vk = std::mem::ManuallyDrop::new(vulkan::Vulkan::new(uireplay::PAGES).map_err(v)?);
    for f in [&vk.sampled.1, &vk.target.1] {
        let size = std::io::Seek::seek(&mut std::fs::File::from(f.try_clone().map_err(|e| (3, e.to_string()))?), std::io::SeekFrom::End(0)).map_err(|e| (3, format!("the size of Vulkan's dma-buf: {e}")))?;
        if size != uireplay::PAGES { return Err((3, format!("refused: Vulkan's dma-buf has {size:#x} bytes, the picture {:#x}", uireplay::PAGES))) }
    }
    // Two opaque pictures of which every pixel is another in every colour.
    for i in 0..words {
        let (x, y) = ((i % TARGET.0 as usize) as u32, (i / TARGET.0 as usize) as u32);
        let old = 0xff00_0000 | (x * 37 & 0xff) << 16 | (y * 11 & 0xff) << 8 | (x ^ y) & 0xff;
        vk.put(0, i, old);
        vk.put(1, i, old ^ 0x0080_8080);
    }
    let sync = |r: vulkan::Ready| -> Result<i64, String> { let s = vk.send(r, None)?; let t = done_at(&kernel, &s)?; vk.idle()?; let us = (t as i64 - s.from as i64) / 1000; vk.free(s); Ok(us) };
    let job = Ours { desc, snap, from: [(va, picture(1, vk.sampled.1.as_raw_fd(), uireplay::PAGES))], into: vk.target.1.as_raw_fd() };

    let (began, mut passes) = (std::time::Instant::now(), Vec::new());
    let told = |p: &[(u64, i64)]| {
        let mut t: Vec<i64> = p.iter().map(|x| x.1).collect();
        t.sort();
        let least = t.first().copied().unwrap_or(0);
        format!("{} passes of Vulkan's, {least} / {} / {} us, now {:?} MHz; late (ms, us) and the ms between them: {:?}", t.len(), t.get(t.len() / 2).copied().unwrap_or(0), t.last().copied().unwrap_or(0), uiclock::now(),
            late(p))
    };
    while !quiet(&passes) {
        if began.elapsed().as_secs() >= 30 {
            println!("RESULT: NOT QUIET for {QUIET_MS} ms in 30 s: {}; nothing of ours was sent", told(&passes));
            return Ok(8);
        }
        let us = sync(vk.pass().map_err(v)?).map_err(v)?;
        passes.push((began.elapsed().as_millis() as u64, us));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    println!("quiet after {} ms: {}", began.elapsed().as_millis(), told(&passes));

    session(exec).map_err(ours)?;
    let (mut drawn, mut ta, mut d3) = (Vec::new(), 0, 0);
    for k in 0..2 {
        sync(vk.reset(k).map_err(v)?).map_err(v)?;
        let t = job.lay(exec).map_err(ours)?;
        let before = uiclock::now();
        exec.ui_kick(t, None).map_err(ours)?;
        let waited = exec.ui_wait(t);
        println!("the clock before and after our job: {before:?} to {:?} MHz", uiclock::now());
        waited.map_err(ours)?;
        let e = exec.ui_ends(t).ok_or_else(|| (3, "the kernel gave no times of our job".to_string()))?;
        exec.ui_release(t);
        ta = (e.ta as i64 - e.kicked as i64) / 1000;
        d3 = (e.d3 as i64 - e.kicked as i64) / 1000;
        println!("alone, from {}: TA {ta} us after the kick, 3D {d3} us", ["old", "new"][k]);
        sync(vk.take().map_err(v)?).map_err(v)?;
        drawn.push((0..words).map(|i| vk.word(2, i)).collect::<Vec<u32>>());
    }
    let apart = drawn[0].iter().zip(&drawn[1]).filter(|(a, b)| a != b).count();
    println!("{apart} of {words} pixels tell what our job was drawn from");
    if apart < words / 100 * 99 || drawn.iter().any(|p| p.contains(&vulkan::WORD)) { return Err((3, "refused: the two pictures do not tell from which our job was drawn, or it drew nothing".into())) }

    let mut usual = [0i64; 2];
    for (q, u) in usual.iter_mut().enumerate() { for _ in 0..3 { *u = (*u).max(sync(vk.ordinary(q).map_err(v)?).map_err(v)?) } }
    let eight = (0..3).map(|_| vk.busy(8, false).and_then(&sync)).collect::<Result<Vec<_>, _>>().map_err(v)?.into_iter().min().unwrap_or(0).max(1);
    println!("usual: an ordinary submit {usual:?} us; eight copies {eight} us; now {:?} MHz", uiclock::now());
    // Copies, and the microseconds they took: of the last round, for the next.
    let mut speed = (8, eight);

    let mut stood = Vec::new();
    for (ms, least) in ROUNDS_MS {
        // Submits of at most 4 ms.
        let each = (speed.0 * 4000 / speed.1).clamp(1, 64) as usize;
        println!("-- {ms} ms, {each} copies a submit{}", if least == 0 { "; control: the first queue's submit comes after our job" } else { "" });
        sync(vk.reset(0).map_err(v)?).map_err(v)?;
        let t = job.lay(exec).map_err(ours)?;
        let n = (speed.0 * 1000 * ms / speed.1).max(1) as usize;
        let ready = (0..n.div_ceil(each)).map(|i| vk.busy(each.min(n - i * each), i + 1 == n.div_ceil(each))).collect::<Result<Vec<_>, _>>().map_err(v)?;
        let mut take = Some(vk.take().map_err(v)?);
        let sent = ready.into_iter().map(|r| vk.send(r, None)).collect::<Result<Vec<_>, _>>().map_err(v)?;
        // The fence of the last covers all sent to the queue before it.
        let (Some(begun), Some(work)) = (sent.first().map(|s| s.at), sent.last()) else { return Err((3, "no work".into())) };
        let us = |t: u64| (t as i64 - begun as i64) / 1000;
        let open = work.file.as_ref().filter(|f| kernel.status(f.as_raw_fd()) == Some(0));
        let Some(file) = open else {
            println!("RESULT: SAYS NOTHING: the long work was over before our kick");
            return Ok(6);
        };
        let file = file.try_clone().map_err(|e| (3, e.to_string()))?;
        let clock = uiclock::now();
        let kicked = smelt_kmd::transport::monotonic_ns();
        exec.ui_kick_behind_another_driver(t, file).map_err(ours)?;
        // Whatever comes of the rest, ours is waited for first: it is on its way.
        // SAFETY: a dup made for the caller.
        let fence = exec.ui_fence(t).map(|f| unsafe { OwnedFd::from_raw_fd(f) });
        let mine = fence.as_ref().ok().and_then(|f| f.try_clone().ok());
        let first = match fence { Ok(f) if least > 0 => take.take().map(|r| vk.send(r, Some(f))), _ => None };
        let waited = exec.ui_wait(t);
        println!("the clock before our kick and after our job: {clock:?} to {:?} MHz", uiclock::now());
        // Said first of all, however it ended.
        println!("from the first submit of {n} copies: our kick at {} us, our 3D's fence {:?} us", us(kicked), mine.as_ref().and_then(|f| kernel.signalled_at(f.as_raw_fd())).map(us));
        for (i, s) in sent.iter().enumerate() { println!("  second queue's submit {}: sent {} us, done {:?} us", i + 1, us(s.at), done_at(&kernel, s).map(us)) }
        if let Some(s) = &first { println!("  first queue's submit: {:?}", s.as_ref().map(|s| (us(s.at), done_at(&kernel, s).map(us)))) }
        if let Err(ExecError::Hang { timed_out: false, timing, .. }) = &waited {
            // It ended, but late: nothing more is sent. The first queue's submit was on its way before, and what it copied is there.
            if let Some(Ok(s)) = &first && let (Ok(end), Ok(long), Some(d3)) = (done_at(&kernel, s), done_at(&kernel, work), mine.as_ref().and_then(|f| kernel.signalled_at(f.as_raw_fd()))) {
                let (mut new, mut old) = (0, 0);
                for i in 0..words { let w = vk.word(2, i); if w == drawn[1][i] { new += 1 } else if w == drawn[0][i] { old += 1 } }
                println!("a: our TA ended {} us after the long work's end; b: the first queue's submit ended {} us after our 3D; its copy: {new} pixels as drawn from new, {old} from old, {} neither",
                    us(kicked + 1000 * timing.ta_us) - us(long), (end as i64 - d3 as i64) / 1000, words - new - old);
            }
            println!("RESULT: OUR LIMIT ended it at {ms} ms: our job took too long, but it ended");
            return Ok(7);
        }
        waited.map_err(ours)?;
        let first = match (first, take) { (Some(s), _) => s, (None, Some(r)) => vk.send(r, None), _ => Err("no submit for the first queue".into()) }.map_err(v)?;
        let end = done_at(&kernel, &first).map_err(v)?;
        let e = exec.ui_ends(t).ok_or_else(|| (3, "the kernel gave no times of our job".to_string()))?;
        exec.ui_release(t);
        let at = first.at;
        let long = done_at(&kernel, work).map_err(v)?;
        vk.idle().map_err(v)?;
        let mut r = Round { open: (long as i64 - e.returned as i64) / 1000, began: (e.ta as i64 - long as i64) / 1000, after: (end as i64 - e.d3 as i64) / 1000, stood: (end as i64 - at as i64) / 1000, wanted: 1000 * least, new: 0, old: 0, other: 0, usual: vec![] };
        for i in 0..words {
            match vk.word(2, i) { w if w == drawn[1][i] => r.new += 1, w if w == drawn[0][i] => r.old += 1, _ => r.other += 1 }
        }
        for q in [0, 1, 0, 1, 0, 1] { r.usual.push((sync(vk.ordinary(q).map_err(v)?).map_err(v)?, usual[q])) }
        speed = (n as i64, us(long).max(1));
        if least > 0 { stood.push(r.stood) }
        println!("our kick {} to {} us, TA ended {} us, 3D {} us, fences not done {}; from the long work's end to our 3D's: {} us, alone from the kick {d3} us; the first queue's submit returned {} us, done {} us",
            us(e.kicked), us(e.returned), us(e.ta), us(e.d3), e.waits, (e.d3 as i64 - long as i64) / 1000, us(at), us(end));
        println!("{r:?}");
        match verdict(ta, &r) {
            Shown::Good if least == 0 => println!("good: our job waited for Vulkan, both queues go on as usual"),
            Shown::Good => println!("good: our job waited for Vulkan, Vulkan's first queue stood {} us for our job, both queues go on as usual", r.stood),
            Shown::Nothing => { println!("RESULT: SAYS NOTHING: the long work was open for {} us after our kick, our TA takes {ta}; the first queue stood {} us, wanted {}", r.open, r.stood, r.wanted); return Ok(6) }
            Shown::Not(why) => { println!("RESULT: NOT GOOD at {ms} ms, after {stood:?} us: {}", why.join("; ")); return Ok(5) }
        }
    }
    println!("RESULT: GOOD: the first queue stood {stood:?} us; a, b and c hold, and no call and no fence of Vulkan's failed; the kernel's log is still to be read");
    Ok(0)
}

fn run() -> Result<i32, (i32, String)> {
    let u = |e: String| (2, e);
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(target_os = "android")]
    if args == ["--clock"] { return look_at_the_clock() }
    let (long, args): (Vec<&String>, Vec<&String>) = args.iter().partition(|a| *a == "--30ms");
    let (is_dry, paths): (Vec<&String>, Vec<&String>) = args.into_iter().partition(|a| *a == "--dry");
    let [pm4, display] = paths[..] else { return Err(u(USAGE.into())) };
    let pm4 = Path::new(pm4);
    let mut base = IosBase::load_pm4(pm4).map_err(u)?;
    base.size = TARGET;
    let make = || if is_dry.is_empty() { ReplayKicker::for_pm4(pm4, &base) } else { dry(pm4, &base) }.map_err(u);
    let shown = uireplay::second(&mut make()?, &Snapshot::load_tri(Path::new(display)).map_err(u)?, &mut |l| println!("{l}")).map_err(u)?;
    if shown.desc.layout.image_size != uireplay::PAGES || shown.desc.target.row_pitch() as usize != uireplay::ROW { return Err(u("refused: the display's job has a target of another size".into())) }
    let mut exec = make()?.exec;
    if !long.is_empty() { let e = Arc::get_mut(&mut exec).ok_or_else(|| u("somebody else holds the executor".into()))?; (e.hang_us, e.total_us) = (LIMIT_US, LIMIT_US); }
    let exec = std::mem::ManuallyDrop::new(exec);
    if !is_dry.is_empty() {
        // On the recorder, which says that each file has 1 MiB and that every fence is done: the job is laid out and sent, and a kick behind a file that is done is refused by name.
        let mut desc = shown.desc.clone();
        desc.layout.image_size = 0x10_0000;
        let job = Ours { desc: &desc, snap: &shown.job, from: [(shown.va, picture(1, 98, 0x10_0000))], into: 99 };
        let go = || { session(&exec)?; let t = job.lay(&exec)?; let r = exec.ui_kick_behind_another_driver(t, std::fs::File::open(pm4.join("tri.cmd")).map_err(|e| ExecError::Region(e.to_string()))?.into()); exec.ui_kick(t, None)?; exec.ui_wait(t)?; Ok::<_, ExecError>(r) };
        println!("dry: nothing is sent; behind a file that is done: {:?}", go().map_err(|e| u(format!("{e:?}")))?);
        return Ok(0);
    }
    #[cfg(not(target_os = "android"))]
    return Err(u("only --dry works here".into()));
    #[cfg(target_os = "android")]
    rounds(&exec, &shown.desc, &shown.job, shown.va)
}

fn main() {
    let code = run().unwrap_or_else(|(c, e)| { eprintln!("vk_long: {e}"); c });
    // Not a return: nothing of the GPU's is freed on the way out.
    std::process::exit(code);
}
