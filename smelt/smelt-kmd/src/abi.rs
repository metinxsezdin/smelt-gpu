//! Bridge call layouts for pvrsrvkm, DDK 26.1.6967606 only.
//!
//! Every struct is the exact byte layout the kernel reads, copied from `pvr/rawtri.c` and `pvr/rawcompute.c`
//! (which follow TI ti-img-rogue-driver 26.1.6967606, `generated/volcanic/*/common_*_bridge.h`).
//! Sizes are checked at compile time.

use core::mem::{offset_of, size_of};

/// Plain bytes: `#[repr(C, packed)]`, integers only, no padding.
///
/// # Safety
/// Implement only for packed structs made of integer fields.
pub unsafe trait Pod: Copy + 'static {
    fn bytes(&self) -> &[u8] {
        // SAFETY: Pod types are packed integer structs: every byte is initialised.
        unsafe { core::slice::from_raw_parts(self as *const Self as *const u8, size_of::<Self>()) }
    }
    fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as above; any byte pattern is a valid value.
        unsafe { core::slice::from_raw_parts_mut(self as *mut Self as *mut u8, size_of::<Self>()) }
    }
}

macro_rules! packed {
    ($( $(#[$m:meta])* pub struct $n:ident { $($f:ident : $t:ty),* $(,)? } = $size:expr; )*) => { $(
        $(#[$m])*
        #[repr(C, packed)]
        #[derive(Clone, Copy, Default, Debug)]
        pub struct $n { $(pub $f: $t),* }
        unsafe impl Pod for $n {}
        const _: () = assert!(size_of::<$n>() == $size);
    )* };
}

/// `DRM_IOWR(0x40, struct pvr_cmd)`, measured.
pub const PVR_IOCTL: u32 = 0xc020_6440;
pub const DRM_VERSION_IOCTL: u32 = 0xc040_6400;
/// PVR_SYNC_IOC_RENAME on /dev/pvr_sync, 32-byte name, measured.
pub const SYNC_RENAME_IOCTL: u32 = 0x4020_6441;

pub const DDK_MAJOR: i32 = 26;
pub const DDK_MINOR: i32 = 1;
pub const DDK_BUILD: u32 = 6_967_606;
pub const DDK_VERSION: u32 = 0x1a_0001;
/// CONNECT output on the Pixel 10 Pro (DXT-48-1536), all captures.
pub const BVNC: u64 = 0x0047_0002_0990_04bc;
/// PVRSRV_ERROR_RETRY: the firmware still uses the object.
pub const ERROR_RETRY: u32 = 25;

packed! {
    pub struct PvrCmd { group: u32, func: u32, input: u64, output: u64, in_size: u32, out_size: u32 } = 32;
    pub struct DrmVersion { major: i32, minor: i32, patch: i32, pad: u32, name_len: u64, name: u64,
        date_len: u64, date: u64, desc_len: u64, desc: u64 } = 64;
    /// No input (DISCONNECT, ALLOCSYNCPRIMITIVEBLOCK): in_size 0.
    pub struct Empty {} = 0;
    pub struct OutErr { err: u32 } = 4;
    pub struct InHandle { h: u64 } = 8;
    pub struct OutHandle { h: u64, err: u32 } = 12;

    pub struct InConnect { build_opts: u32, ddk_build: u32, ddk_version: u32, flags: u32 } = 16;
    pub struct OutConnect { bvnc: u64, err: u32, caps: u32, arch: u8 } = 17;
    pub struct InAlign { ptr: u64, size: u32 } = 12;

    pub struct InCtx { kernel_ctx: u8 } = 1;
    pub struct OutCtx { ctx: u64, private: u64, err: u32, cacheline: u32 } = 24;
    pub struct InHeapDetails { name: u64, cfg: u32, idx: u32, name_size: u32 } = 20;
    pub struct OutHeapDetails { base: u64, len: u64, reserved: u64, name: u64,
        err: u32, mgr_flags: u32, log2_page: u32, log2_import: u32, vmra: u32 } = 52;
    pub struct InHeap { ctx: u64, cfg: u32, idx: u32 } = 16;
    pub struct InAlloc { flags: u64, size: u64, map_table: u64, annot: u64,
        annot_len: u32, log2_page: u32, n_phys: u32, n_virt: u32, pdump: u32, pid: u32 } = 56;
    pub struct OutAlloc { out_flags: u64, pmr: u64, err: u32 } = 20;
    pub struct InMap { addr: u64, flags: u64, len: u64, heap: u64, pmr: u64 } = 40;
    pub struct InSparse { res: u64, pages: u64, count: u32 } = 20;
    pub struct InFbsc { entries: u64, ctx: u64 } = 16;

    pub struct OutSync { block: u64, pmr: u64, err: u32, size: u32, fw_addr: u32 } = 28;
    pub struct InSyncSet { block: u64, index: u32, value: u32 } = 16;

    pub struct InRenderCtx { robust: u64, private: u64, frag: u64, framework: u64, geom: u64, prio: i32,
        flags: u32, frag_size: u32, framework_size: u32, geom_size: u32, max_3d_ms: u32, max_ta_ms: u32, ccb: u32 } = 72;
    pub struct InFreeList { res: u64, private: u64, global: u64, grow: u32, threshold: u32, init: u32, max: u32,
        check: u8 } = 41;
    pub struct InHwrt { vheap: u64, mlists: u64, pm_states: u64, tail_ptrs: u64, out_handles: u64, free_lists: u64,
        max_rts: u16 } = 50;
    pub struct InRender { deadline: u64, hwrt: u64, msaa: u64, pr_block: u64, rctx: u64, zs: u64,
        upd3d_off: u64, upd3d_val: u64, tafence_off: u64, tafence_val: u64, updta_off: u64, updta_val: u64,
        sync_flags: u64, cmd_3d: u64, cmd_pr: u64, cmd_ta: u64, name_ta: u64, name_3d: u64,
        upd3d_blocks: u64, tafence_blocks: u64, updta_blocks: u64, sync_pmrs: u64,
        check_ta: i32, check_3d: i32, tl_ta: i32, tl_3d: i32,
        size_3d: u32, size_pr: u32, n_upd3d: u32, n_tafence: u32, n_updta: u32, job_ref: u32, draws: u32,
        indices: u32, mrts: u32, pdump: u32, pr_off: u32, pr_val: u32, rt_size: u32, n_sync_pmr: u32, size_ta: u32,
        abort: u8, kick_3d: u8, kick_pr: u8, kick_ta: u8 } = 256;
    pub struct OutRender { err: u32, fence_ta: i32, fence_3d: i32 } = 12;

    pub struct InTransferCtx { robust: u64, private: u64, fw_cmd: u64, prio: i32, flags: u32, fw_cmd_size: u32,
        deadline_ms: u32, ccb: u32 } = 44;
    pub struct InTransferSubmit { deadline_us: u64, tctx: u64, sync_flags: u64, upd_off: u64, upd_val: u64,
        fw_cmd: u64, fence_name: u64, sync_pmrs: u64, upd_blocks: u64,
        check_fence: i32, export_fence: i32, timeline: i32, ch1: u32, ch2: u32, upd_count: u32, cmd_size: u32,
        job_ref: u32, pdump: u32, sync_count: u32 } = 112;
    pub struct OutSubmit { err: u32, fence: i32 } = 8;

    pub struct InComputeCtx { robust: u64, private: u64, data: u64, fw_cmd: u64, prio: i32, data_size: u32,
        flags: u32, fw_cmd_size: u32, deadline_ms: u32, ccb: u32 } = 56;
    pub struct InKickCdm { deadline_us: u64, cctx: u64, upd_off: u64, upd_val: u64, sync_flags: u64, cmd: u64,
        fence_name: u64, upd_blocks: u64, sync_pmrs: u64, check_fence: i32, export_fence: i32, timeline: i32,
        upd_count: u32, cmd_size: u32, job_ref: u32, workgroups: u32, workitems: u32, pdump: u32,
        sync_count: u32 } = 112;
    pub struct OutKickCdm { err: u32, fence: i32, int_job_ref: u32 } = 12;

    // Outside memory (pvr/MEMSHARE-NOTES.md). Not seen in any capture; layouts from TI 26.1.6967606
    // generated/volcanic/{mmextmem,dmabuf,cache}_bridge/common_*_bridge.h.
    /// 22.0 PhysmemWrapExtMem: a CPU range of the calling process (page aligned) becomes a PMR. Out: OutHandle.
    pub struct InWrapExtMem { cpu_va: u64, flags: u64, size: u64 } = 24;
    /// 11.0 PhysmemImportDmaBuf.
    pub struct InImportDmaBuf { flags: u64, name: u64, fd: i32, name_size: u32 } = 24;
    pub struct OutImportDmaBuf { align: u64, size: u64, pmr: u64, err: u32 } = 28;
    /// 11.1 PhysmemExportDmaBuf: In is InHandle (the PMR).
    pub struct OutExportDmaBuf { err: u32, fd: i32 } = 8;
    /// 13.1 CacheOpExec: CPU cache maintenance on a PMR range; `addr` is the CPU address of the range, if mapped.
    pub struct InCacheOpExec { addr: u64, offset: u64, size: u64, pmr: u64, op: u32 } = 36;

    // Texture-state heap (pvr/TEXTURE-NOTES 11.1, 13.1): vendor packets k00L/k02L seq 117-128; sent by rawtex on the phone (q1-q7).
    /// 6.31 DEVMEMINTRESERVERANGE: base, size, heap handle. Out: OutHandle (reservation).
    pub struct InReserveRange { base: u64, size: u64, heap: u64 } = 24;
    /// 6.15: an address range for memory that is backed later: nothing is mapped. Out: OutHandle (reservation). 130.1 RGXCREATEZSBUFFER takes it with
    /// the memory (6.8). Layouts from the captures (one of each in all 300 log captures); 6.15's name is not known to us.
    pub struct InReserveOnly { base: u64, flags: u64, size: u64, heap: u64 } = 32;
    pub struct InZsBuffer { flags: u64, pmr: u64, res: u64 } = 24;
    /// 6.33 DEVMEMINTMAPPAGES: flags, PMR, reservation, page count, first PMR page, page index in the reservation.
    pub struct InMapPages { flags: u64, pmr: u64, res: u64, count: u32, pmr_page: u32, index: u32 } = 36;
}

/// Bridge groups of outside memory (pvr_bridge.h): 11 is built on every Linux kernel, 22 only with SUPPORT_WRAP_EXTMEM.
pub const GROUP_DMABUF: u32 = 11;
pub const GROUP_CACHE: u32 = 13;
pub const GROUP_MMEXTMEM: u32 = 22;

/// One bridge function: group, function, name, where its output holds eError, and which input bytes are
/// run-dependent: (offset, length, is a kernel handle); the others are user pointers, pid and timeline fds.
/// `mask` is for packet comparison only.
#[derive(Debug)]
pub struct Call {
    pub group: u32,
    pub func: u32,
    pub name: &'static str,
    pub err_off: usize,
    pub mask: &'static [(usize, usize, bool)],
}

macro_rules! o { ($t:ty, $f:ident) => { (offset_of!($t, $f), 8, false) }; ($t:ty, $f:ident, $n:expr) => { (offset_of!($t, $f), $n, false) }; }
macro_rules! h { ($t:ty, $f:ident) => { (offset_of!($t, $f), 8, true) }; }
const H: &[(usize, usize, bool)] = &[(0, 8, true)];

pub const CONNECT: Call = Call { group: 1, func: 0, name: "CONNECT", err_off: offset_of!(OutConnect, err), mask: &[] };
pub const DISCONNECT: Call = Call { group: 1, func: 1, name: "DISCONNECT", err_off: 0, mask: &[] };
pub const ALIGNMENTCHECK: Call = Call { group: 1, func: 10, name: "ALIGNMENTCHECK", err_off: 0, mask: &[o!(InAlign, ptr)] };
pub const SYNC_ALLOC_BLOCK: Call = Call { group: 2, func: 0, name: "ALLOCSYNCPRIMITIVEBLOCK", err_off: offset_of!(OutSync, err), mask: &[] };
pub const SYNC_FREE_BLOCK: Call = Call { group: 2, func: 1, name: "FREESYNCPRIMITIVEBLOCK", err_off: 0, mask: H };
pub const SYNC_PRIM_SET: Call = Call { group: 2, func: 2, name: "SYNCPRIMSET", err_off: 0, mask: H };
pub const PMR_UNREF: Call = Call { group: 6, func: 7, name: "PMRUNREFPMR", err_off: 0, mask: H };
pub const PMR_NEW_RAM: Call = Call { group: 6, func: 8, name: "PHYSMEMNEWRAMBACKEDPMR", err_off: offset_of!(OutAlloc, err),
    mask: &[o!(InAlloc, map_table), o!(InAlloc, annot), o!(InAlloc, pid, 4)] };
pub const CTX_CREATE: Call = Call { group: 6, func: 9, name: "DEVMEMINTCTXCREATE", err_off: offset_of!(OutCtx, err), mask: &[] };
pub const CTX_DESTROY: Call = Call { group: 6, func: 10, name: "DEVMEMINTCTXDESTROY", err_off: 0, mask: H };
pub const HEAP_CREATE: Call = Call { group: 6, func: 11, name: "DEVMEMINTHEAPCREATE", err_off: offset_of!(OutHandle, err), mask: H };
pub const HEAP_DESTROY: Call = Call { group: 6, func: 12, name: "DEVMEMINTHEAPDESTROY", err_off: 0, mask: H };
pub const MAP_PMR: Call = Call { group: 6, func: 16, name: "DEVMEMINTRESERVERANGEANDMAPPMR", err_off: offset_of!(OutHandle, err),
    mask: &[h!(InMap, heap), h!(InMap, pmr)] };
pub const UNRESERVE: Call = Call { group: 6, func: 17, name: "DEVMEMINTUNRESERVERANGE", err_off: 0, mask: H };
pub const SPARSE_ADD: Call = Call { group: 6, func: 18, name: "SPARSEADDBACKING", err_off: 0, mask: &[h!(InSparse, res), o!(InSparse, pages)] };
pub const INVALIDATE_FBSC: Call = Call { group: 6, func: 21, name: "DEVMEMINVALIDATEFBSCTABLE", err_off: 0, mask: &[h!(InFbsc, ctx)] };
pub const HEAP_DETAILS: Call = Call { group: 6, func: 25, name: "HEAPCFGHEAPDETAILS", err_off: offset_of!(OutHeapDetails, err), mask: &[o!(InHeapDetails, name)] };
pub const CDM_CREATE: Call = Call { group: 129, func: 0, name: "RGXCREATECOMPUTECONTEXT", err_off: offset_of!(OutHandle, err),
    mask: &[o!(InComputeCtx, robust), h!(InComputeCtx, private), o!(InComputeCtx, data), o!(InComputeCtx, fw_cmd)] };
pub const CDM_DESTROY: Call = Call { group: 129, func: 1, name: "RGXDESTROYCOMPUTECONTEXT", err_off: 0, mask: H };
pub const CDM_KICK: Call = Call { group: 129, func: 8, name: "RGXKICKCDM", err_off: 0,
    mask: &[h!(InKickCdm, cctx), o!(InKickCdm, upd_off), o!(InKickCdm, upd_val), o!(InKickCdm, sync_flags), o!(InKickCdm, cmd),
        o!(InKickCdm, fence_name), o!(InKickCdm, upd_blocks), o!(InKickCdm, sync_pmrs), o!(InKickCdm, timeline, 4)] };
pub const HWRT_DESTROY: Call = Call { group: 130, func: 0, name: "RGXDESTROYHWRTDATASET", err_off: 0, mask: H };
pub const FREELIST_DESTROY: Call = Call { group: 130, func: 5, name: "RGXDESTROYFREELIST", err_off: 0, mask: H };
pub const RENDER_CTX_DESTROY: Call = Call { group: 130, func: 6, name: "RGXDESTROYRENDERCONTEXT", err_off: 0, mask: H };
pub const KICK_TA3D: Call = Call { group: 130, func: 10, name: "RGXKICKTA3D2", err_off: 0, mask: &[
    h!(InRender, hwrt), h!(InRender, msaa), h!(InRender, pr_block), h!(InRender, rctx), h!(InRender, zs),
    o!(InRender, upd3d_off), o!(InRender, upd3d_val), o!(InRender, tafence_off), o!(InRender, tafence_val),
    o!(InRender, updta_off), o!(InRender, updta_val), o!(InRender, sync_flags), o!(InRender, cmd_3d), o!(InRender, cmd_pr),
    o!(InRender, cmd_ta), o!(InRender, name_ta), o!(InRender, name_3d), o!(InRender, upd3d_blocks),
    o!(InRender, tafence_blocks), o!(InRender, updta_blocks), o!(InRender, sync_pmrs),
    o!(InRender, tl_ta, 4), o!(InRender, tl_3d, 4)] };
pub const HWRT_CREATE: Call = Call { group: 130, func: 11, name: "RGXCREATEHWRTDATASET", err_off: offset_of!(OutHandle, err),
    mask: &[h!(InHwrt, vheap), h!(InHwrt, mlists), h!(InHwrt, pm_states), o!(InHwrt, tail_ptrs), o!(InHwrt, out_handles), o!(InHwrt, free_lists)] };
pub const FREELIST_CREATE: Call = Call { group: 130, func: 12, name: "RGXCREATEFREELIST", err_off: offset_of!(OutHandle, err),
    mask: &[h!(InFreeList, res), h!(InFreeList, private), h!(InFreeList, global)] };
pub const RENDER_CTX_CREATE: Call = Call { group: 130, func: 13, name: "RGXCREATERENDERCONTEXT", err_off: offset_of!(OutHandle, err),
    mask: &[o!(InRenderCtx, robust), h!(InRenderCtx, private), o!(InRenderCtx, frag), o!(InRenderCtx, framework), o!(InRenderCtx, geom)] };
pub const TDM_CREATE: Call = Call { group: 137, func: 0, name: "RGXTDMCREATETRANSFERCONTEXT", err_off: offset_of!(OutHandle, err),
    mask: &[o!(InTransferCtx, robust), h!(InTransferCtx, private), o!(InTransferCtx, fw_cmd)] };
pub const TDM_DESTROY: Call = Call { group: 137, func: 1, name: "RGXTDMDESTROYTRANSFERCONTEXT", err_off: 0, mask: H };
pub const TDM_SUBMIT: Call = Call { group: 137, func: 4, name: "RGXTDMSUBMITTRANSFER2", err_off: 0,
    mask: &[h!(InTransferSubmit, tctx), o!(InTransferSubmit, sync_flags), o!(InTransferSubmit, upd_off), o!(InTransferSubmit, upd_val),
        o!(InTransferSubmit, fw_cmd), o!(InTransferSubmit, fence_name), o!(InTransferSubmit, sync_pmrs),
        o!(InTransferSubmit, upd_blocks), o!(InTransferSubmit, timeline, 4)] };

pub const WRAP_EXT_MEM: Call = Call { group: GROUP_MMEXTMEM, func: 0, name: "PHYSMEMWRAPEXTMEM", err_off: offset_of!(OutHandle, err),
    mask: &[o!(InWrapExtMem, cpu_va)] };
pub const IMPORT_DMABUF: Call = Call { group: GROUP_DMABUF, func: 0, name: "PHYSMEMIMPORTDMABUF", err_off: offset_of!(OutImportDmaBuf, err),
    mask: &[o!(InImportDmaBuf, name), o!(InImportDmaBuf, fd, 4)] };
pub const EXPORT_DMABUF: Call = Call { group: GROUP_DMABUF, func: 1, name: "PHYSMEMEXPORTDMABUF", err_off: offset_of!(OutExportDmaBuf, err),
    mask: H };
pub const RESERVE_RANGE: Call = Call { group: 6, func: 31, name: "DEVMEMINTRESERVERANGE", err_off: offset_of!(OutHandle, err),
    mask: &[h!(InReserveRange, heap)] };
pub const RESERVE_ONLY: Call = Call { group: 6, func: 15, name: "6.15 (reserve a range)", err_off: offset_of!(OutHandle, err),
    mask: &[h!(InReserveOnly, heap)] };
pub const ZSBUFFER_CREATE: Call = Call { group: 130, func: 1, name: "RGXCREATEZSBUFFER", err_off: offset_of!(OutHandle, err),
    mask: &[h!(InZsBuffer, pmr), h!(InZsBuffer, res)] };
pub const MAP_PAGES: Call = Call { group: 6, func: 33, name: "DEVMEMINTMAPPAGES", err_off: 0,
    mask: &[h!(InMapPages, pmr), h!(InMapPages, res)] };
pub const CACHE_OP_EXEC: Call = Call { group: GROUP_CACHE, func: 1, name: "CACHEOPEXEC", err_off: 0,
    mask: &[o!(InCacheOpExec, addr), h!(InCacheOpExec, pmr)] };

/// Every call this crate makes, for lookups by (group, func).
pub const CALLS: &[&Call] = &[
    &CONNECT, &DISCONNECT, &ALIGNMENTCHECK, &SYNC_ALLOC_BLOCK, &SYNC_FREE_BLOCK, &SYNC_PRIM_SET, &PMR_UNREF, &PMR_NEW_RAM,
    &CTX_CREATE, &CTX_DESTROY, &HEAP_CREATE, &HEAP_DESTROY, &MAP_PMR, &UNRESERVE, &SPARSE_ADD, &INVALIDATE_FBSC,
    &HEAP_DETAILS, &CDM_CREATE, &CDM_DESTROY, &CDM_KICK, &HWRT_DESTROY, &FREELIST_DESTROY, &RENDER_CTX_DESTROY,
    &KICK_TA3D, &HWRT_CREATE, &FREELIST_CREATE, &RENDER_CTX_CREATE, &TDM_CREATE, &TDM_DESTROY, &TDM_SUBMIT,
    &WRAP_EXT_MEM, &IMPORT_DMABUF, &EXPORT_DMABUF, &CACHE_OP_EXEC, &RESERVE_RANGE, &MAP_PAGES, &RESERVE_ONLY, &ZSBUFFER_CREATE,
];

pub fn call_by_id(group: u32, func: u32) -> Option<&'static Call> {
    CALLS.iter().copied().find(|c| c.group == group && c.func == func)
}

/// Packet comparison helper: every masked field that is nonzero becomes 1 (zero stays zero, so null-ness is kept).
/// `handles`: mask kernel handles too (else only pointers, pid and fds).
pub fn mask_packet(group: u32, func: u32, input: &[u8], handles: bool) -> Vec<u8> {
    let mut v = input.to_vec();
    if let Some(c) = call_by_id(group, func) {
        for &(off, n, is_handle) in c.mask {
            if (handles || !is_handle) && off + n <= v.len() && v[off..off + n].iter().any(|&b| b != 0) {
                v[off..off + n].fill(0);
                v[off] = 1;
            }
        }
    }
    v
}

/// CAPTURE: client alignment table sent by the vendor (36 words); the kernel compares it with its firmware layout.
pub const ALIGN_CHECKS: [u32; 36] = [
    0x1b8, 0, 8, 0x1b0, 0x1b4, 0xf30, 8, 0xdb0, 0xde8, 0x448, 8, 0x234, 0x9a0, 0x910, 0x934, 0x958, 0x97c, 0xb0,
    0x10, 0x248, 0x10, 0x78, 8, 0x48, 0, 8, 0x10, 0x18, 0x20, 0x100, 0x50, 0x58, 0x70, 0x10, 0x38, 8,
];

/// Heap bases of heap config 0 by index (6.25 output in every capture).
pub const HEAP_BASES: [u64; 16] = [
    0x8000, 0x80_0000_0000, 0xb8_0000_0000, 0xda_0000_0000, 0xe0_0000_0000, 0xe9_0000_0000, 0xeb_0000_0000, 0xec_0000_0000,
    0xec_4000_0000, 0xed_0000_0000, 0xee_0000_0000, 0xef_0000_0000, 0xf0_0000_0000, 0xf2_0000_0000, 0xfa_0000_0000, 0xfa_4000_0000,
];
