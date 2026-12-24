//! Sync primitives, timelines and fences, GPU contexts, free lists, HWRT data sets and the three submits.

use crate::abi;
use crate::{Buffer, Device, Error, MemContext, Result};

fn name32(s: &str) -> [u8; 32] {
    let mut n = [0u8; 32];
    let b = s.as_bytes();
    let k = b.len().min(31);
    n[..k].copy_from_slice(&b[..k]);
    n
}

/// A block of sync primitives (firmware-visible counters).
pub struct SyncBlock<'d> {
    dev: &'d Device,
    block: u64,
    fw_addr: u32,
    size: u32,
}

impl<'d> SyncBlock<'d> {
    pub fn new(dev: &'d Device) -> Result<Self> {
        let mut o = abi::OutSync::default();
        dev.call(&abi::SYNC_ALLOC_BLOCK, &abi::Empty {}, &mut o)?;
        Ok(SyncBlock { dev, block: o.block, fw_addr: o.fw_addr, size: o.size })
    }
    pub fn set(&self, index: u32, value: u32) -> Result<()> {
        self.dev.call(&abi::SYNC_PRIM_SET, &abi::InSyncSet { block: self.block, index, value }, &mut abi::OutErr::default())
    }
    /// Firmware address of the block (prim `i` is at + 4 * i).
    pub fn fw_addr(&self) -> u32 {
        self.fw_addr
    }
    pub fn size(&self) -> u32 {
        self.size
    }
    pub fn handle(&self) -> u64 {
        self.block
    }
}

impl Drop for SyncBlock<'_> {
    fn drop(&mut self) {
        self.dev.release(&abi::SYNC_FREE_BLOCK, self.block);
    }
}

/// A named /dev/pvr_sync timeline; kicks put their fences on it.
pub struct Timeline<'d> {
    dev: &'d Device,
    fd: i32,
}

impl<'d> Timeline<'d> {
    pub fn new(dev: &'d Device, name: &str) -> Result<Self> {
        let fd = dev.transport().open_timeline(&name32(name)).map_err(|errno| Error::Os { what: "pvr_sync timeline", errno })?;
        Ok(Timeline { dev, fd })
    }
    pub fn fd(&self) -> i32 {
        self.fd
    }
}

impl Drop for Timeline<'_> {
    fn drop(&mut self) {
        self.dev.transport().close(self.fd);
    }
}

/// A sync_file fd from a kick. [`Fence::wait`] poisons the device when it does not signal.
pub struct Fence<'d> {
    dev: &'d Device,
    fd: i32,
    what: &'static str,
}

impl<'d> Fence<'d> {
    fn new(dev: &'d Device, fd: i32, what: &'static str) -> Self {
        Fence { dev, fd, what }
    }
    pub fn fd(&self) -> i32 {
        self.fd
    }
    /// When the kernel marked it done (CLOCK_MONOTONIC, ns), once it is: the job's end without this thread's wake-up.
    pub fn signalled_at(&self) -> Option<u64> {
        self.dev.transport().signalled_at(self.fd)
    }
    /// What the kernel says of it: 1 done, 0 not yet, below 0 an error; None if it cannot say.
    pub fn status(&self) -> Option<i32> {
        self.dev.transport().status(self.fd)
    }
    /// Another descriptor of its sync file, for another driver to wait for: the caller's to close, or to give away. It says when the job ended, not that it drew.
    pub fn share(&self) -> Result<i32> {
        self.dev.transport().dup(self.fd).map_err(|errno| Error::Os { what: "dup a fence", errno })
    }
    /// Ok when signalled within `timeout_ms`, without an error. Otherwise the device is poisoned (nothing is freed any more,
    /// the GPU may still use every buffer) and the error is returned.
    pub fn wait(&self, timeout_ms: i32) -> Result<()> {
        match self.dev.transport().poll(self.fd, timeout_ms) {
            Ok(true) => match self.status() {
                Some(errno) if errno < 0 => {
                    let e = Error::Fence { what: self.what, errno };
                    self.dev.poison(e.clone());
                    Err(e)
                }
                _ => Ok(()),
            },
            Ok(false) => {
                let e = Error::FenceTimeout(self.what);
                self.dev.poison(e.clone());
                Err(e)
            }
            Err(errno) => {
                let e = Error::Os { what: "poll fence", errno };
                self.dev.poison(e.clone());
                Err(e)
            }
        }
    }
}

impl Drop for Fence<'_> {
    fn drop(&mut self) {
        self.dev.transport().close(self.fd);
    }
}

/// What a kick waits for on the GPU's side, open as long as this lives: fences of ours ([`Fence::after`]), so no number of a closed or a foreign file can get into a
/// kick by mistake; or, by its own name alone, a file of another driver's ([`After::another_drivers_file`]).
pub struct After<'f> {
    fd: i32,
    /// How many fences it stands for: those that were not done.
    pub count: usize,
    /// Merged here: closed at the end.
    merged: Option<&'f Device>,
    /// Another driver's.
    another: bool,
}

#[cfg(unix)]
impl<'f> After<'f> {
    /// A sync file that is NOT ours, for a kick to wait for: another driver's word that its work is done. For a tool that asks whether the GPU does wait (examples/vk_long.rs), and nothing
    /// else: whoever waits for another driver can be made to wait for ever, or in a circle. None: it is done. An error: it ended with one, or the kernel does not know it for a fence.
    pub fn another_drivers_file(dev: &Device, file: std::os::fd::BorrowedFd<'f>) -> Result<Option<After<'f>>> {
        use std::os::fd::AsRawFd as _;
        let fd = file.as_raw_fd();
        match dev.transport().status(fd) {
            Some(0) => Ok(Some(After { fd, count: 1, merged: None, another: true })),
            Some(errno) if errno < 0 => Err(Error::Fence { what: "another driver's", errno }),
            Some(_) => Ok(None),
            None => Err(Error::Input(format!("descriptor {fd} is no fence the kernel knows"))),
        }
    }
}

impl<'f> Fence<'f> {
    /// `fences` for a kick to wait for: those not done yet, as one. None: all are done. An error: one of them ended with an error, or the kernel does not know it
    /// for a fence; then nothing that needs it may be sent.
    pub fn after(fences: &[&'f Fence<'f>]) -> Result<Option<After<'f>>> {
        let mut all: Option<After<'f>> = None;
        for f in fences {
            match f.status() {
                Some(0) => {}
                Some(errno) if errno < 0 => return Err(Error::Fence { what: f.what, errno }),
                Some(_) => continue,
                None => return Err(Error::Input(format!("descriptor {} is no fence the kernel knows", f.fd))),
            }
            all = Some(match all {
                None => After { fd: f.fd, count: 1, merged: None, another: false },
                Some(a) => After { fd: f.dev.transport().merge(a.fd, f.fd).map_err(|errno| Error::Os { what: "merge fences", errno })?, count: a.count + 1, merged: Some(f.dev), another: false },
            });
        }
        Ok(all)
    }
}

impl Drop for After<'_> {
    fn drop(&mut self) {
        // The kernel took its own hold in the kick.
        if let Some(d) = self.merged { d.transport().close(self.fd) }
    }
}

/// Settings of RGXCREATERENDERCONTEXT. The framework command is always empty (as the vendor sends it).
pub struct RenderContextDesc<'a> {
    pub priority: i32,
    pub flags: u32,
    /// Static fragment (3D) context state words (RGX_CONTEXT_DATA, opaque).
    pub frag_state: &'a [u8],
    /// Static geometry (TA) context state words.
    pub geom_state: &'a [u8],
    pub max_3d_deadline_ms: u32,
    pub max_ta_deadline_ms: u32,
    pub ccb_size: u32,
}

/// A render (TA + 3D) context.
pub struct RenderContext<'m> {
    mem: &'m MemContext<'m>,
    h: u64,
}

impl<'m> RenderContext<'m> {
    pub fn new(mem: &'m MemContext<'m>, d: &RenderContextDesc) -> Result<Self> {
        let fw0 = [0u8; 16];
        let ir = abi::InRenderCtx {
            robust: 0, private: mem.private_data(), frag: d.frag_state.as_ptr() as u64, framework: fw0.as_ptr() as u64,
            geom: d.geom_state.as_ptr() as u64, prio: d.priority, flags: d.flags, frag_size: d.frag_state.len() as u32,
            framework_size: 0, geom_size: d.geom_state.len() as u32, max_3d_ms: d.max_3d_deadline_ms,
            max_ta_ms: d.max_ta_deadline_ms, ccb: d.ccb_size,
        };
        let mut o = abi::OutHandle::default();
        mem.device().call(&abi::RENDER_CTX_CREATE, &ir, &mut o)?;
        Ok(RenderContext { mem, h: o.h })
    }

    /// RGXKICKTA3D2: one TA and one 3D command (no partial render command), each with one sync update.
    /// Returns the TA and 3D fences.
    pub fn kick(&self, k: &RenderKick) -> Result<(Fence<'m>, Fence<'m>)> {
        self.kick_after(k, None)
    }

    /// [`kick`](Self::kick), but the GPU starts the job, its TA first, when `after` is done (`hCheckFence`, pvr/GFX-NOTES.md "Making a kick wait").
    pub fn kick_after(&self, k: &RenderKick, after: Option<&After>) -> Result<(Fence<'m>, Fence<'m>)> {
        self.give(k, after, None)
    }

    /// [`kick`](Self::kick), but the job's 3D alone starts when `after` is done; its TA does not wait (`hCheckFence3D`, as the vendor's driver does it where a submit waits at the pixel stages: 12 kicks of
    /// `vkrows`). Right only where the vertex stage reads nothing of what `after` stands for, and that is the caller's to know. NOT SHOWN on the phone when this was written: `row3d`, part A, asks.
    ///
    /// By the kernel's source (rgxta3d.c of the phone's own number) the fence goes in front of the partial render, so it holds only in a kick that asks for one. Ours always does.
    pub fn kick_pixels_after(&self, k: &RenderKick, after: &After) -> Result<(Fence<'m>, Fence<'m>)> {
        if after.another { return Err(Error::Input("refused: kick-3d-fence: a file of another driver's".into())) }
        self.give(k, None, Some(after))
    }

    fn give(&self, k: &RenderKick, ta: Option<&After>, d3: Option<&After>) -> Result<(Fence<'m>, Fence<'m>)> {
        let dev = self.mem.device();
        let blk = [k.sync.handle()];
        let (off3, val3) = ([k.update_3d.offset], [k.update_3d.value]);
        let (offta, valta) = ([k.update_ta.offset], [k.update_ta.value]);
        let none = [0u32; 1];
        let noblk = [0u64; 1];
        let (nta, n3d) = (name32("TA"), name32("3D"));
        let p = |x: *const u8| x as u64;
        let i = abi::InRender {
            hwrt: k.hwrt.handles[0], msaa: k.spill.map_or(0, |s| s.h), pr_block: k.sync.handle(), rctx: self.h,
            upd3d_off: p(off3.as_ptr().cast()), upd3d_val: p(val3.as_ptr().cast()),
            tafence_off: p(none.as_ptr().cast()), tafence_val: p(none.as_ptr().cast()),
            updta_off: p(offta.as_ptr().cast()), updta_val: p(valta.as_ptr().cast()), sync_flags: p(none.as_ptr().cast()),
            cmd_3d: p(k.cmd_3d.as_ptr()), cmd_ta: p(k.cmd_ta.as_ptr()), name_ta: p(nta.as_ptr()), name_3d: p(n3d.as_ptr()),
            upd3d_blocks: p(blk.as_ptr().cast()), tafence_blocks: p(noblk.as_ptr().cast()),
            updta_blocks: p(blk.as_ptr().cast()), sync_pmrs: p(noblk.as_ptr().cast()),
            check_ta: ta.map_or(-1, |a| a.fd), check_3d: d3.map_or(-1, |a| a.fd), tl_ta: k.ta_timeline.fd(), tl_3d: k.timeline_3d.fd(),
            size_3d: k.cmd_3d.len() as u32, n_upd3d: 1, n_updta: 1, job_ref: k.job_ref,
            pr_off: k.update_pr.offset, pr_val: k.update_pr.value, size_ta: k.cmd_ta.len() as u32,
            kick_3d: 1, kick_pr: 1, kick_ta: 1,
            ..Default::default()
        };
        // The kernel would drop the fence and say nothing.
        if i.check_3d != -1 && (i.kick_pr, i.kick_ta) != (1, 1) { return Err(Error::Input("refused: kick-3d-fence-without-pr".into())) }
        let mut o = abi::OutRender { err: 0, fence_ta: -1, fence_3d: -1 };
        std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
        dev.call(&abi::KICK_TA3D, &i, &mut o)?;
        Ok((Fence::new(dev, o.fence_ta, "TA"), Fence::new(dev, o.fence_3d, "3D")))
    }
}

impl Drop for RenderContext<'_> {
    fn drop(&mut self) {
        self.mem.device().release(&abi::RENDER_CTX_DESTROY, self.h);
    }
}

/// A sync prim update: byte offset in the block and the value written when the job is done.
#[derive(Clone, Copy, Debug)]
pub struct Update {
    pub offset: u32,
    pub value: u32,
}

/// Where a render stores its tiles when the parameter memory runs out in the middle of it. The kernel backs its memory only when the firmware asks. The
/// vendor makes one for every render and hands it to those with a colour that is not stored (capui1, capui2). Never freed before the disconnect.
pub struct SpillBuffer<'m> {
    h: u64,
    _mem: std::marker::PhantomData<&'m ()>,
}

impl<'m> SpillBuffer<'m> {
    /// `size`: padded width x height x the pixel's tile bytes, these rounded up to a power of two.
    pub fn new(mem: &'m MemContext<'m>, va: u64, size: u64) -> Result<Self> {
        const FLAGS: u64 = 0x8303;
        let (pmr, res) = mem.deferred(va, size, FLAGS, "RGXExportableSPMBuff")?;
        let mut o = abi::OutHandle::default();
        mem.device().call(&abi::ZSBUFFER_CREATE, &abi::InZsBuffer { flags: FLAGS, pmr, res }, &mut o)?;
        if o.h == 0 {
            return Err(Error::NoHandle("RGXCREATEZSBUFFER"));
        }
        Ok(SpillBuffer { h: o.h, _mem: std::marker::PhantomData })
    }
}

/// One render kick.
pub struct RenderKick<'a> {
    /// The kick's `hMSAAScratchBuffer`.
    pub spill: Option<&'a SpillBuffer<'a>>,
    pub hwrt: &'a HwrtSet<'a>,
    pub sync: &'a SyncBlock<'a>,
    pub update_ta: Update,
    pub update_3d: Update,
    pub update_pr: Update,
    pub cmd_ta: &'a [u8],
    pub cmd_3d: &'a [u8],
    pub ta_timeline: &'a Timeline<'a>,
    pub timeline_3d: &'a Timeline<'a>,
    pub job_ref: u32,
}

/// A parameter-manager free list over a buffer; local lists name their global list.
pub struct FreeList<'m> {
    mem: &'m MemContext<'m>,
    h: u64,
}

impl<'m> FreeList<'m> {
    /// Sizes in pages: `grow`, `threshold` (percent), `init`, `max`.
    pub fn new(mem: &'m MemContext<'m>, pm: &'m Buffer<'m>, global: Option<&'m FreeList<'m>>, grow: u32, threshold: u32,
               init: u32, max: u32) -> Result<Self> {
        let i = abi::InFreeList {
            res: pm.reservation(), private: mem.private_data(), global: global.map_or(0, |g| g.h), grow, threshold, init, max,
            check: 0,
        };
        let mut o = abi::OutHandle::default();
        mem.device().call(&abi::FREELIST_CREATE, &i, &mut o)?;
        Ok(FreeList { mem, h: o.h })
    }
}

impl Drop for FreeList<'_> {
    fn drop(&mut self) {
        self.mem.device().release(&abi::FREELIST_DESTROY, self.h);
    }
}

/// A HWRT data set (one render target's PM state). It owns its local free list, destroyed right after it.
pub struct HwrtSet<'m> {
    mem: &'m MemContext<'m>,
    handles: [u64; 2],
    _local: FreeList<'m>,
}

impl<'m> HwrtSet<'m> {
    /// `tail_ptrs`: GPU addresses of the tail pointer arrays (one per render target).
    pub fn new(mem: &'m MemContext<'m>, mlist: &'m Buffer<'m>, pm_state: &'m Buffer<'m>, tail_ptrs: &[u64],
               local: FreeList<'m>, global: &'m FreeList<'m>) -> Result<Self> {
        let mut handles = [0u64; 2];
        let fls = [local.h, global.h];
        let i = abi::InHwrt {
            vheap: 0, mlists: mlist.reservation(), pm_states: pm_state.reservation(), tail_ptrs: tail_ptrs.as_ptr() as u64,
            out_handles: handles.as_mut_ptr() as u64, free_lists: fls.as_ptr() as u64, max_rts: tail_ptrs.len() as u16,
        };
        let mut o = abi::OutHandle::default();
        mem.device().call(&abi::HWRT_CREATE, &i, &mut o)?;
        let set = HwrtSet { mem, handles, _local: local };
        if handles[0] == 0 || handles[1] == 0 {
            return Err(Error::NoHandle("RGXCREATEHWRTDATASET"));
        }
        Ok(set)
    }
}

impl Drop for HwrtSet<'_> {
    fn drop(&mut self) {
        let dev = self.mem.device();
        dev.release(&abi::HWRT_DESTROY, self.handles[1]);
        dev.release(&abi::HWRT_DESTROY, self.handles[0]);
    }
}

/// A transfer (TDM) context.
pub struct TransferContext<'m> {
    mem: &'m MemContext<'m>,
    h: u64,
}

impl<'m> TransferContext<'m> {
    /// rawfill/rawtri use priority 1, flags 4, CCB size 0x10 (packed U8.8), deadline 0xffffffff.
    pub fn new(mem: &'m MemContext<'m>, priority: i32, flags: u32, deadline_ms: u32, ccb: u32) -> Result<Self> {
        let fw0 = [0u8; 16];
        let i = abi::InTransferCtx { robust: 0, private: mem.private_data(), fw_cmd: fw0.as_ptr() as u64, prio: priority, flags,
            fw_cmd_size: 0, deadline_ms, ccb };
        let mut o = abi::OutHandle::default();
        mem.device().call(&abi::TDM_CREATE, &i, &mut o)?;
        Ok(TransferContext { mem, h: o.h })
    }
    /// RGXTDMSUBMITTRANSFER2 of one firmware command, no sync updates.
    pub fn submit(&self, cmd: &[u8], timeline: &Timeline, job_ref: u32, pdump_flags: u32, fence_name: &str) -> Result<Fence<'m>> {
        let dev = self.mem.device();
        let name = name32(fence_name);
        let i = abi::InTransferSubmit {
            tctx: self.h, fw_cmd: cmd.as_ptr() as u64, fence_name: name.as_ptr() as u64, check_fence: -1, export_fence: -1,
            timeline: timeline.fd(), cmd_size: cmd.len() as u32, job_ref, pdump: pdump_flags, ..Default::default()
        };
        let mut o = abi::OutSubmit { err: 0, fence: -1 };
        std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
        dev.call(&abi::TDM_SUBMIT, &i, &mut o)?;
        Ok(Fence::new(dev, o.fence, "TDM"))
    }
}

impl Drop for TransferContext<'_> {
    fn drop(&mut self) {
        self.mem.device().release(&abi::TDM_DESTROY, self.h);
    }
}

/// A compute (CDM) context.
pub struct ComputeContext<'m> {
    mem: &'m MemContext<'m>,
    h: u64,
}

impl<'m> ComputeContext<'m> {
    /// `data`: RGX_CONTEXT_DATA_COMP (context-switch PDS words, opaque). rawcompute: priority 1, flags 0,
    /// deadline 0xffffffff, CCB 0 (default).
    pub fn new(mem: &'m MemContext<'m>, priority: i32, data: &[u8], flags: u32, deadline_ms: u32, ccb: u32) -> Result<Self> {
        let fw0 = [0u8; 16];
        let i = abi::InComputeCtx { robust: 0, private: mem.private_data(), data: data.as_ptr() as u64, fw_cmd: fw0.as_ptr() as u64,
            prio: priority, data_size: data.len() as u32, flags, fw_cmd_size: 0, deadline_ms, ccb };
        let mut o = abi::OutHandle::default();
        mem.device().call(&abi::CDM_CREATE, &i, &mut o)?;
        Ok(ComputeContext { mem, h: o.h })
    }
    /// RGXKICKCDM of one firmware command, no sync updates (workgroup counts 0, as captured).
    pub fn kick(&self, cmd: &[u8], timeline: &Timeline, job_ref: u32, fence_name: &str) -> Result<Fence<'m>> {
        let dev = self.mem.device();
        let name = name32(fence_name);
        let flags = [0u32; 1];
        let i = abi::InKickCdm {
            cctx: self.h, sync_flags: flags.as_ptr() as u64, cmd: cmd.as_ptr() as u64, fence_name: name.as_ptr() as u64,
            check_fence: -1, export_fence: -1, timeline: timeline.fd(), cmd_size: cmd.len() as u32, job_ref,
            ..Default::default()
        };
        let mut o = abi::OutKickCdm { err: 0, fence: -1, int_job_ref: 0 };
        std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
        dev.call(&abi::CDM_KICK, &i, &mut o)?;
        Ok(Fence::new(dev, o.fence, "CDM"))
    }
}

impl Drop for ComputeContext<'_> {
    fn drop(&mut self) {
        self.mem.device().release(&abi::CDM_DESTROY, self.h);
    }
}
