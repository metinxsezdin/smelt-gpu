// vk_wait: does Vulkan's queue wait on the GPU for a fence of ours? A chain of recorded jobs on our own kick (`smelt_platform::uifence`), and right behind the last kick a
// tiny Vulkan submit (it fills four bytes) in the same process. Run on the phone only with iOS shut down.
//
//   vk_wait [--dry] PM4DIR JOBDIR DISPLAYDIR
//
// Twice the same: first the control, without telling Vulkan of the fence, then with a dup of the last job's 3D fence imported into a binary semaphore (SYNC_FD, temporary)
// that the Vulkan submit waits for. What counts is the kernel's own time of the end of both, ours by its 3D fence, Vulkan's by the SYNC_FD of its fence:
//   control: Vulkan ends while our chain still runs: the two overlap, so an order seen with the fence is the fence's.
//   fence:   Vulkan ends after our last 3D, though it was submitted so long before that it would have been done, by what it took in the control.
// Before the first chain, Vulkan fills once alone, so its first submit's start-up is not in the numbers. No retry; the first late or bad fence is the end.
// Submits: 24 of ours (6 jobs, each chain with its slots made before), 3 of Vulkan's. No picture is judged and nothing of iOS's is touched. --dry: no GPU at all.
//
// Exit: 0 Vulkan waited, 2 usage or refused (nothing sent), 3 refused or an error, 4 hang (nothing is freed), 5 it did not wait, 6 says nothing: no overlap in the control.

#[cfg(target_os = "android")]
use smelt_platform::ExecError;
use smelt_platform::iosgpu::{IosBase, ReplayKicker};
use smelt_platform::uifence::{self, Link, Wait};
use smelt_platform::uipass::{BGRA8, ROOM, TARGET};
use smelt_platform::uireplay;
use smelt_cmd::desc::{Desc, Format, Target, Tiling};
use smelt_cmd::snap::Snapshot;
use std::path::Path;

const USAGE: &str = "vk_wait [--dry] PM4DIR JOBDIR DISPLAYDIR";
const LINKS: usize = 6;
/// The control says something only if Vulkan was done this long before our last job, in microseconds.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const OVERLAP_US: i64 = 300;

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown { Waits, DoesNotWait, Nothing }

/// A chain's end and Vulkan's, by the kernel's times, in microseconds.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ended {
    /// Vulkan's submit after our last 3D; below 0 it was done before.
    behind: i64,
    /// Our last 3D after the return of Vulkan's submit: so long our fence was open.
    open: i64,
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn verdict(control: Ended, fenced: Ended) -> Shown {
    // That it ended before what it was to wait for is an answer whatever the control says.
    if fenced.behind < 0 { return Shown::DoesNotWait }
    // From its submit to its end, with our jobs beside it and nothing to wait for.
    let took = control.open + control.behind;
    if control.behind > -OVERLAP_US || fenced.open < took + OVERLAP_US { Shown::Nothing } else { Shown::Waits }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_order_counts_only_where_the_control_overlapped_and_the_fence_was_open() {
        let of = |behind, open| Ended { behind, open };
        for (control, fenced, want) in [
            (of(-900, 1200), of(40, 1200), Shown::Waits), (of(-300, 500), of(0, 500), Shown::Waits),
            // The control was hardly done before our last job, or after it.
            (of(-299, 500), of(40, 500), Shown::Nothing), (of(500, 100), of(40, 900), Shown::Nothing),
            // Submitted too late to have been done before in any case.
            (of(-900, 1200), of(40, 599), Shown::Nothing), (of(-900, 1200), of(40, -5), Shown::Nothing),
            (of(-900, 1200), of(-1, 1200), Shown::DoesNotWait), (of(500, 0), of(-200, 300), Shown::DoesNotWait),
        ] {
            assert_eq!(verdict(control, fenced), want, "{control:?} {fenced:?}");
        }
    }
}

#[cfg(target_os = "android")]
mod vulkan {
    use ash::{khr, vk};
    use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};

    /// A submit: when it returned, when its fence's file was there, and that; None: it was done by then.
    pub struct Sent {
        pub at: u64,
        pub asked: u64,
        pub file: Option<OwnedFd>,
    }

    pub struct Vulkan {
        _entry: ash::Entry,
        _instance: ash::Instance,
        device: ash::Device,
        queue: vk::Queue,
        command: vk::CommandBuffer,
        fence: vk::Fence,
        semaphore: vk::Semaphore,
        semaphore_fd: khr::external_semaphore_fd::Device,
        fence_fd: khr::external_fence_fd::Device,
    }

    impl Vulkan {
        /// Everything is made here, so that a submit is the call alone. Nothing is destroyed: the process ends after the test.
        pub fn new() -> Result<Vulkan, String> {
            let e = |what: &'static str| move |r: vk::Result| format!("{what}: {r:?}");
            // SAFETY: the system's own loader; every object below is made of live ones, with the structures its call names.
            unsafe {
                let entry = ash::Entry::load().map_err(|x| format!("libvulkan: {x}"))?;
                let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_3);
                let instance = entry.create_instance(&vk::InstanceCreateInfo::default().application_info(&app), None).map_err(e("vkCreateInstance"))?;
                let physical = *instance.enumerate_physical_devices().map_err(e("devices"))?.first().ok_or("no device")?;
                let mut of = vk::ExternalSemaphoreProperties::default();
                instance.get_physical_device_external_semaphore_properties(physical, &vk::PhysicalDeviceExternalSemaphoreInfo::default().handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD), &mut of);
                println!("binary semaphore, SYNC_FD: features {:#x} (1 exportable, 2 importable), compatible {:#x}", of.external_semaphore_features.as_raw(), of.compatible_handle_types.as_raw());
                if !of.external_semaphore_features.contains(vk::ExternalSemaphoreFeatureFlags::IMPORTABLE) { return Err("a SYNC_FD cannot be imported".into()) }
                let mut of = vk::ExternalFenceProperties::default();
                instance.get_physical_device_external_fence_properties(physical, &vk::PhysicalDeviceExternalFenceInfo::default().handle_type(vk::ExternalFenceHandleTypeFlags::SYNC_FD), &mut of);
                println!("fence, SYNC_FD: features {:#x} (1 exportable, 2 importable)", of.external_fence_features.as_raw());
                if !of.external_fence_features.contains(vk::ExternalFenceFeatureFlags::EXPORTABLE) { return Err("a fence gives no SYNC_FD: no time of the kernel's".into()) }
                let family = instance.get_physical_device_queue_family_properties(physical).iter().position(|q| q.queue_flags.contains(vk::QueueFlags::GRAPHICS)).ok_or("no queue")? as u32;
                let queues = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&[1.0])];
                let names = [khr::external_semaphore_fd::NAME.as_ptr(), khr::external_fence_fd::NAME.as_ptr()];
                let device = instance.create_device(physical, &vk::DeviceCreateInfo::default().queue_create_infos(&queues).enabled_extension_names(&names), None).map_err(e("vkCreateDevice"))?;
                let buffer = device.create_buffer(&vk::BufferCreateInfo::default().size(4096).usage(vk::BufferUsageFlags::TRANSFER_DST), None).map_err(e("vkCreateBuffer"))?;
                let needs = device.get_buffer_memory_requirements(buffer);
                let memory = device.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(needs.size).memory_type_index(needs.memory_type_bits.trailing_zeros()), None).map_err(e("vkAllocateMemory"))?;
                device.bind_buffer_memory(buffer, memory, 0).map_err(e("vkBindBufferMemory"))?;
                let pool = device.create_command_pool(&vk::CommandPoolCreateInfo::default().queue_family_index(family), None).map_err(e("vkCreateCommandPool"))?;
                let command = device.allocate_command_buffers(&vk::CommandBufferAllocateInfo::default().command_pool(pool).command_buffer_count(1)).map_err(e("vkAllocateCommandBuffers"))?[0];
                // Used again only after its fence.
                device.begin_command_buffer(command, &vk::CommandBufferBeginInfo::default()).map_err(e("vkBeginCommandBuffer"))?;
                device.cmd_fill_buffer(command, buffer, 0, 4, 7);
                device.end_command_buffer(command).map_err(e("vkEndCommandBuffer"))?;
                let mut export = vk::ExportFenceCreateInfo::default().handle_types(vk::ExternalFenceHandleTypeFlags::SYNC_FD);
                let fence = device.create_fence(&vk::FenceCreateInfo::default().push_next(&mut export), None).map_err(e("vkCreateFence"))?;
                let semaphore = device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None).map_err(e("vkCreateSemaphore"))?;
                Ok(Vulkan {
                    queue: device.get_device_queue(family, 0),
                    semaphore_fd: khr::external_semaphore_fd::Device::new(&instance, &device),
                    fence_fd: khr::external_fence_fd::Device::new(&instance, &device),
                    _entry: entry, _instance: instance, device, command, fence, semaphore,
                })
            }
        }

        /// Fills four bytes, behind `after` if there is one. Nothing is waited for.
        pub fn fill(&self, after: Option<OwnedFd>) -> Result<Sent, String> {
            let e = |what: &'static str| move |r: vk::Result| format!("{what}: {r:?}");
            let (waits, stages) = ([self.semaphore], [vk::PipelineStageFlags::ALL_COMMANDS]);
            let commands = [self.command];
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

/// One chain, and Vulkan's submit right behind its last kick.
#[cfg(target_os = "android")]
fn chain(exec: &smelt_platform::PvrExecutor, links: &[Link], vk: &vulkan::Vulkan, fenced: bool) -> Result<Ended, (i32, String)> {
    use std::os::fd::{FromRawFd as _, OwnedFd};
    let mut sent = Err("Vulkan was not reached".to_string());
    let ran = uifence::run_with(exec, links, Wait::Gpu, &mut |exec, last| {
        // SAFETY: a dup made for the caller.
        let after = if fenced { Some(unsafe { OwnedFd::from_raw_fd(exec.ui_fence(last)?) }) } else { None };
        sent = vk.fill(after);
        // Our chain is waited for in any case; what went wrong in Vulkan is said after it.
        Ok(())
    });
    let ran = ran.map_err(|e| (if matches!(e, ExecError::Hang { .. }) { 4 } else { 3 }, format!("our chain: {e:?}")))?;
    uifence::times(&ran).into_iter().for_each(|l| println!("{l}"));
    let (at, theirs) = sent.and_then(|f| Ok((f.at, done_at(&f)?))).map_err(|e| (3, e))?;
    let ours = ran.ends.last().copied().flatten().ok_or_else(|| (3, "the kernel gave no time of our last job".to_string()))?;
    let us = |t: u64| (t as i64 - ours.kicked as i64) / 1000;
    println!("last job kicked at 0, 3D ended {} us; Vulkan's submit returned {} us, ended {} us", us(ours.d3), us(at), us(theirs));
    Ok(Ended { behind: us(theirs) - us(ours.d3), open: us(ours.d3) - us(at) })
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
    let mut links = vec![Link { desc: &known.desc, job: &first, source: None, before: before.as_deref() }];
    links.extend((1..LINKS).map(|_| Link { desc: &shown.desc, job: &shown.job, source: Some(shown.va), before: None }));
    println!("{LINKS} jobs a chain, 2 chains: {} submits of ours, 3 of Vulkan's", 2 * uifence::submits(LINKS, Wait::Gpu));
    if !is_dry.is_empty() {
        // The chain itself, on the recorder: what can be refused is refused here.
        let exec = std::mem::ManuallyDrop::new(make()?.exec);
        uifence::run_with(&exec, &links, Wait::Gpu, &mut |_, _| Ok(())).map_err(|e| u(format!("{e:?}")))?;
        println!("dry: nothing is sent");
        return Ok(0);
    }
    #[cfg(not(target_os = "android"))]
    return Err(u("only --dry works here".into()));
    #[cfg(target_os = "android")]
    {
        // Kept for good: the process ends after the test, and after an error nothing may be freed.
        let vk = std::mem::ManuallyDrop::new(vulkan::Vulkan::new().map_err(|e| (3, e))?);
        done_at(&vk.fill(None).map_err(|e| (3, e))?).map_err(|e| (3, e))?;
        println!("-- control: Vulkan is not told of our fence");
        let exec = std::mem::ManuallyDrop::new(make()?.exec);
        let control = chain(&exec, &links, &vk, false)?;
        println!("-- fence: Vulkan's submit waits for our last 3D");
        let exec = std::mem::ManuallyDrop::new(make()?.exec);
        let fenced = chain(&exec, &links, &vk, true)?;
        println!("Vulkan ended {} us after our last 3D without the fence, {} us with it, submitted {} us before that 3D's end", control.behind, fenced.behind, fenced.open);
        let (line, code) = match verdict(control, fenced) {
            Shown::Waits => ("WAITS: Vulkan's queue waits for our fence on the GPU", 0),
            Shown::DoesNotWait => ("DOES NOT WAIT", 5),
            Shown::Nothing => ("SAYS NOTHING: Vulkan was not done well before our last job without the fence, or came too late with it", 6),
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
