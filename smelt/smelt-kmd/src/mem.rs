//! Memory context, heaps, GPU address ranges and buffers (PMR + reserve/map + CPU map).

use crate::abi;
use crate::{Device, Error, Result};
use std::cell::RefCell;

const PAGE: u64 = 0x1000;
/// PVRSRV_MEMALLOCFLAG_GPU_WRITEABLE (`pvrsrv_memallocflags.h`).
pub const GPU_WRITEABLE: u64 = 1 << 1;

/// What the kernel reported for an opened heap.
#[derive(Clone, Copy, Debug)]
pub struct HeapInfo {
    pub index: u32,
    pub base: u64,
    pub len: u64,
    pub reserved: u64,
}

struct Heap {
    info: HeapInfo,
    handle: u64,
    /// Holds a reservation that only the disconnect releases (texture-state heap): not destroyed on drop.
    keep: bool,
    /// Ranges in use, sorted by start: (start, end).
    used: Vec<(u64, u64)>,
}

impl Heap {
    fn take(&mut self, va: u64, size: u64) -> Result<()> {
        let end = va.checked_add(size).ok_or(Error::BadRange { va, size })?;
        if !va.is_multiple_of(PAGE) || size == 0 || !size.is_multiple_of(PAGE) || va < self.info.base || end > self.info.base + self.info.len {
            return Err(Error::BadRange { va, size });
        }
        let i = self.used.partition_point(|r| r.1 <= va);
        if self.used.get(i).is_some_and(|r| r.0 < end) {
            return Err(Error::BadRange { va, size });
        }
        self.used.insert(i, (va, end));
        Ok(())
    }
    /// First fit after the reserved start of the heap.
    fn find(&self, size: u64, align: u64) -> Option<u64> {
        let align = align.max(PAGE);
        let up = |x: u64| x.div_ceil(align) * align;
        let mut at = up(self.info.base + self.info.reserved);
        for &(s, e) in &self.used {
            if e <= at {
                continue;
            }
            if s >= at + size {
                break;
            }
            at = up(e);
        }
        (at + size <= self.info.base + self.info.len).then_some(at)
    }
    fn give_back(&mut self, va: u64) {
        self.used.retain(|r| r.0 != va);
    }
}

/// Where a buffer goes: a fixed GPU address (its heap is the open heap with the highest base below it), or the
/// first free range of a heap.
#[derive(Clone, Copy, Debug)]
pub enum Place {
    At(u64),
    Heap { index: u32, align: u64 },
}

/// A device memory context and the heaps opened in it. Heaps are destroyed in reverse order, then the context.
pub struct MemContext<'d> {
    dev: &'d Device,
    ctx: u64,
    private: u64,
    heaps: RefCell<Vec<Heap>>,
}

impl<'d> MemContext<'d> {
    pub fn new(dev: &'d Device) -> Result<Self> {
        let mut oc = abi::OutCtx::default();
        dev.call(&abi::CTX_CREATE, &abi::InCtx { kernel_ctx: 0 }, &mut oc)?;
        Ok(MemContext { dev, ctx: oc.ctx, private: oc.private, heaps: RefCell::default() })
    }
    pub fn device(&self) -> &'d Device {
        self.dev
    }
    /// The private data handle the context-creating calls need.
    pub fn private_data(&self) -> u64 {
        self.private
    }
    pub fn handle(&self) -> u64 {
        self.ctx
    }

    /// Heap details (config 0) and heap creation.
    pub fn open_heap(&self, index: u32) -> Result<HeapInfo> {
        let mut name = [0u8; 160];
        let ih = abi::InHeapDetails { name: name.as_mut_ptr() as u64, cfg: 0, idx: index, name_size: name.len() as u32 };
        let mut oh = abi::OutHeapDetails::default();
        self.dev.call(&abi::HEAP_DETAILS, &ih, &mut oh)?;
        let info = HeapInfo { index, base: oh.base, len: oh.len, reserved: oh.reserved };
        let mut o = abi::OutHandle::default();
        self.dev.call(&abi::HEAP_CREATE, &abi::InHeap { ctx: self.ctx, cfg: 0, idx: index }, &mut o)?;
        self.heaps.borrow_mut().push(Heap { info, handle: o.h, keep: false, used: Vec::new() });
        Ok(info)
    }

    /// DEVMEMINVALIDATEFBSCTABLE (the vendor calls it with 1 before it maps a compressed image).
    pub fn invalidate_fbsc_table(&self, entries: u64) -> Result<()> {
        self.dev.call(&abi::INVALIDATE_FBSC, &abi::InFbsc { entries, ctx: self.ctx }, &mut abi::OutErr::default())
    }

    /// A RAM-backed buffer: PMR, reserve+map at a GPU address, CPU map when flags have both CPU bits (0x30).
    /// `name` is the PMR annotation. Flags: GPU r/w bits 0-1, CPU r/w bits 4-5, ZERO_ON_ALLOC bit 31.
    pub fn alloc(&self, place: Place, size: u64, flags: u64, name: &str) -> Result<Buffer<'_>> {
        self.alloc_sparse(place, size, flags, name, 1, &[])
    }

    /// As [`MemContext::alloc`], with `virt_chunks` virtual pages of which page 0 is backed, then the
    /// `pages` added by SPARSEADDBACKING (as the vendor's spill buffer).
    pub fn alloc_sparse(&self, place: Place, size: u64, flags: u64, name: &str, virt_chunks: u32, pages: &[u32]) -> Result<Buffer<'_>> {
        let (hi, va) = {
            let mut heaps = self.heaps.borrow_mut();
            let (hi, va) = match place {
                Place::At(va) => {
                    let hi = heaps.iter().enumerate().filter(|(_, h)| h.info.base <= va).max_by_key(|(_, h)| h.info.base)
                        .map(|(i, _)| i).ok_or(Error::NoHeap(va))?;
                    (hi, va)
                }
                Place::Heap { index, align } => {
                    let hi = heaps.iter().position(|h| h.info.index == index).ok_or(Error::NoHeap(index as u64))?;
                    let va = heaps[hi].find(size, align).ok_or(Error::NoSpace { heap: index, size })?;
                    (hi, va)
                }
            };
            heaps[hi].take(va, size)?;
            (hi, va)
        };
        let mut b = Buffer { mem: self, heap: hi, va, size, kernel_size: size, flags, pmr: 0, res: 0, cpu: std::ptr::null_mut() };
        let mut annot = name.as_bytes().to_vec();
        annot.push(0);
        let map_table = [0u32; 1];
        let ia = abi::InAlloc {
            flags, size, map_table: map_table.as_ptr() as u64, annot: annot.as_ptr() as u64, annot_len: annot.len() as u32,
            log2_page: 12, n_phys: 1, n_virt: virt_chunks, pdump: 0, pid: std::process::id(),
        };
        let mut oa = abi::OutAlloc::default();
        self.dev.call(&abi::PMR_NEW_RAM, &ia, &mut oa)?;
        b.pmr = oa.pmr;
        let heap = self.heaps.borrow()[hi].handle;
        // Mapping flags in every captured call: the alloc flags without bits 14, 31 and 32 up.
        let im = abi::InMap { addr: va, flags: flags & 0x7fff_bfff, len: size, heap, pmr: b.pmr };
        let mut oh = abi::OutHandle::default();
        self.dev.call(&abi::MAP_PMR, &im, &mut oh)?;
        b.res = oh.h;
        if !pages.is_empty() {
            let is = abi::InSparse { res: b.res, pages: pages.as_ptr() as u64, count: pages.len() as u32 };
            self.dev.call(&abi::SPARSE_ADD, &is, &mut abi::OutErr::default())?;
        }
        if flags & 0x30 == 0x30 {
            let len = usize::try_from(size).map_err(|_| Error::BadRange { va, size })?;
            b.cpu = self.dev.transport().map(b.pmr, len).map_err(|errno| Error::Os { what: "mmap", errno })?;
        }
        Ok(b)
    }
}

impl MemContext<'_> {
    /// Handle of an opened heap, marked as holding a reservation that stays until the disconnect: this heap and the
    /// context are then not destroyed on drop (the reservation's release packets are not captured; the vendor never
    /// sends them). For [`crate::TextureStateHeap`].
    pub(crate) fn heap_handle_kept(&self, index: u32) -> Option<u64> {
        let mut heaps = self.heaps.borrow_mut();
        let h = heaps.iter_mut().find(|h| h.info.index == index)?;
        h.keep = true;
        Some(h.handle)
    }
}

impl MemContext<'_> {
    /// Memory that the firmware has backed when it needs it, and an address range for it, nothing mapped: (PMR, reservation), 6.8 then 6.15 as the
    /// vendor. Both stay until the disconnect (their release packets are not captured), and so do the heap and the context. For [`crate::SpillBuffer`].
    pub(crate) fn deferred(&self, va: u64, size: u64, flags: u64, name: &str) -> Result<(u64, u64)> {
        let (hi, va) = self.reserve_va(Place::At(va), size)?;
        let heap = {
            let mut heaps = self.heaps.borrow_mut();
            heaps[hi].keep = true;
            heaps[hi].handle
        };
        let mut annot = name.as_bytes().to_vec();
        annot.push(0);
        let map_table = [0u32; 1];
        let ia = abi::InAlloc {
            flags, size, map_table: map_table.as_ptr() as u64, annot: annot.as_ptr() as u64, annot_len: annot.len() as u32,
            log2_page: 12, n_phys: 1, n_virt: 1, pdump: 0, pid: std::process::id(),
        };
        let mut oa = abi::OutAlloc::default();
        self.dev.call(&abi::PMR_NEW_RAM, &ia, &mut oa)?;
        let mut oh = abi::OutHandle::default();
        self.dev.call(&abi::RESERVE_ONLY, &abi::InReserveOnly { base: va, flags, size, heap }, &mut oh)?;
        Ok((oa.pmr, oh.h))
    }
}

impl Drop for MemContext<'_> {
    fn drop(&mut self) {
        let mut kept = false;
        for h in self.heaps.get_mut().iter().rev() {
            if h.keep { kept = true; continue; }
            self.dev.release(&abi::HEAP_DESTROY, h.handle);
        }
        if !kept {
            self.dev.release(&abi::CTX_DESTROY, self.ctx);
        }
    }
}

/// One GPU buffer. On drop: CPU unmap, unreserve, PMR unref (the last two not after a poison).
pub struct Buffer<'m> {
    mem: &'m MemContext<'m>,
    heap: usize,
    va: u64,
    size: u64,
    /// The PMR size the kernel reported (imports); otherwise `size`.
    kernel_size: u64,
    flags: u64,
    pmr: u64,
    res: u64,
    cpu: *mut u8,
}

impl Buffer<'_> {
    pub fn va(&self) -> u64 {
        self.va
    }
    pub fn size(&self) -> u64 {
        self.size
    }
    /// For an imported dma-buf the size 11.0 reported (at least [`Buffer::size`]); otherwise the same as `size`.
    pub fn kernel_size(&self) -> u64 {
        self.kernel_size
    }
    pub fn flags(&self) -> u64 {
        self.flags
    }
    /// The reservation handle (free lists and HWRT sets take it).
    pub fn reservation(&self) -> u64 {
        self.res
    }
    pub fn is_cpu_mapped(&self) -> bool {
        !self.cpu.is_null()
    }
    fn word(&self, i: usize) -> Option<*mut u32> {
        (!self.cpu.is_null() && (i as u64 + 1) * 4 <= self.size).then(|| (self.cpu as *mut u32).wrapping_add(i))
    }
    /// Word `i` (volatile), or None outside the buffer / without a CPU map.
    pub fn read(&self, i: usize) -> Option<u32> {
        // SAFETY: in bounds of the live mapping.
        self.word(i).map(|p| unsafe { p.read_volatile() })
    }
    /// Writes word `i` (volatile); false outside the buffer / without a CPU map.
    pub fn write(&self, i: usize, v: u32) -> bool {
        // SAFETY: in bounds of the live mapping.
        self.word(i).map(|p| unsafe { p.write_volatile(v) }).is_some()
    }
    /// Writes `words` from word `at`, four at a time where they are aligned so; false, and nothing written, if they do not fit.
    /// No barrier: the caller's next kick has one.
    pub fn write_words(&self, at: usize, words: &[u32]) -> bool {
        if self.cpu.is_null() || (at + words.len()) as u64 * 4 > self.size {
            return false;
        }
        let head = (at.next_multiple_of(4) - at).min(words.len());
        let (fours, tail) = words[head..].as_chunks::<4>();
        // SAFETY: all in bounds of the live mapping, whose start is page aligned, so `at + head` is 16-byte aligned.
        unsafe {
            let p = (self.cpu as *mut u32).add(at);
            words[..head].iter().enumerate().for_each(|(i, w)| p.add(i).write_volatile(*w));
            let q = p.add(head) as *mut u128;
            fours.iter().enumerate().for_each(|(i, w)| q.add(i).write_volatile(std::mem::transmute::<[u32; 4], u128>(*w)));
            let q = p.add(head + 4 * fours.len());
            tail.iter().enumerate().for_each(|(i, w)| q.add(i).write_volatile(*w));
        }
        true
    }
    /// Reads words from word `at` on into `out`, four at a time; `at` and the length are multiples of 4. False if they are not or do not fit.
    pub fn read_words(&self, at: usize, out: &mut [u32]) -> bool {
        if self.cpu.is_null() || !at.is_multiple_of(4) || !out.len().is_multiple_of(4) || (at + out.len()) as u64 * 4 > self.size {
            return false;
        }
        // SAFETY: in bounds of the live mapping, whose start is page aligned.
        let p = unsafe { (self.cpu as *const u32).add(at) } as *const u128;
        for (i, w) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            // SAFETY: as above.
            *w = unsafe { std::mem::transmute::<u128, [u32; 4]>(p.add(i).read_volatile()) };
        }
        true
    }
    /// Copies little-endian words in from word `at`; false if they do not fit.
    pub fn write_bytes(&self, at: usize, bytes: &[u8]) -> bool {
        if bytes.len() % 4 != 0 || self.word(at + bytes.len() / 4 - 1).is_none() && !bytes.is_empty() {
            return false;
        }
        for (k, c) in bytes.as_chunks::<4>().0.iter().enumerate() {
            self.write(at + k, u32::from_le_bytes(*c));
        }
        std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
        true
    }
}

impl Drop for Buffer<'_> {
    fn drop(&mut self) {
        let dev = self.mem.dev;
        if !self.cpu.is_null() {
            // SAFETY: cpu/size come from map() in alloc_sparse; the buffer is going away.
            unsafe { dev.transport().unmap(self.cpu, self.size as usize) };
        }
        dev.release(&abi::UNRESERVE, self.res);
        dev.release(&abi::PMR_UNREF, self.pmr);
        if !dev.is_poisoned() {
            self.mem.heaps.borrow_mut()[self.heap].give_back(self.va);
        }
    }
}

/// The buffers of one job: add in any order, get references that live as long as the set; freed in reverse order.
pub struct BufferSet<'m> {
    bufs: RefCell<Vec<*mut Buffer<'m>>>,
}

impl<'m> BufferSet<'m> {
    pub fn new() -> Self {
        BufferSet { bufs: RefCell::default() }
    }
    pub fn add(&self, b: Buffer<'m>) -> &Buffer<'m> {
        let p = Box::into_raw(Box::new(b));
        self.bufs.borrow_mut().push(p);
        // SAFETY: the box is only freed in Drop, which needs &mut self, so no reference handed out outlives it.
        unsafe { &*p }
    }
    /// Buffers in the order they were added.
    pub fn iter(&self) -> impl Iterator<Item = &Buffer<'m>> {
        let v: Vec<*mut Buffer<'m>> = self.bufs.borrow().clone();
        // SAFETY: as in add().
        v.into_iter().map(|p| unsafe { &*p })
    }
    pub fn len(&self) -> usize {
        self.bufs.borrow().len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Default for BufferSet<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for BufferSet<'_> {
    fn drop(&mut self) {
        while let Some(p) = self.bufs.get_mut().pop() {
            // SAFETY: made by Box::into_raw in add(), dropped once.
            drop(unsafe { Box::from_raw(p) });
        }
    }
}

// ---- Outside memory: pages the GPU uses without a copy (pvr/MEMSHARE-NOTES.md) ----

/// CPU cache maintenance on a buffer range (PVRSRV_CACHE_OP values of the DDK: clean 1, invalidate 2, flush 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheOp {
    /// Write dirty CPU lines back (before the GPU reads what the CPU wrote).
    Clean = 1,
    /// Drop CPU lines (after the GPU wrote, before the CPU reads).
    Invalidate = 2,
    /// Both.
    Flush = 3,
}

impl<'d> MemContext<'d> {
    /// A GPU address range for an outside PMR: the same placement rules as [`MemContext::alloc`].
    fn reserve_va(&self, place: Place, size: u64) -> Result<(usize, u64)> {
        let mut heaps = self.heaps.borrow_mut();
        let (hi, va) = match place {
            Place::At(va) => {
                let hi = heaps.iter().enumerate().filter(|(_, h)| h.info.base <= va).max_by_key(|(_, h)| h.info.base)
                    .map(|(i, _)| i).ok_or(Error::NoHeap(va))?;
                (hi, va)
            }
            Place::Heap { index, align } => {
                let hi = heaps.iter().position(|h| h.info.index == index).ok_or(Error::NoHeap(index as u64))?;
                let va = heaps[hi].find(size, align).ok_or(Error::NoSpace { heap: index, size })?;
                (hi, va)
            }
        };
        heaps[hi].take(va, size)?;
        Ok((hi, va))
    }

    /// Maps an outside PMR made by `make` (which returns the PMR handle) at a GPU address. The buffer has no
    /// CPU map of its own: the pages stay where their owner mapped them.
    /// `make` returns the PMR handle and the size the kernel reported for it. `flags`: what the memory was made with; `map`: how the GPU is to see it.
    fn map_outside(&self, place: Place, size: u64, flags: u64, map: u64, make: impl FnOnce() -> Result<(u64, u64)>) -> Result<Buffer<'_>> {
        if size == 0 || !size.is_multiple_of(PAGE) {
            return Err(Error::Input(format!("outside memory size {size:#x} is not a whole number of pages")));
        }
        let (hi, va) = self.reserve_va(place, size)?;
        let mut b = Buffer { mem: self, heap: hi, va, size, kernel_size: size, flags, pmr: 0, res: 0, cpu: std::ptr::null_mut() };
        (b.pmr, b.kernel_size) = make()?;
        if b.pmr == 0 {
            return Err(Error::NoHandle("outside PMR"));
        }
        let heap = self.heaps.borrow()[hi].handle;
        let im = abi::InMap { addr: va, flags: map & 0x7fff_bfff, len: size, heap, pmr: b.pmr };
        let mut oh = abi::OutHandle::default();
        self.dev.call(&abi::MAP_PMR, &im, &mut oh)?;
        b.res = oh.h;
        Ok(b)
    }

    /// 22.0 PHYSMEMWRAPEXTMEM: `size` bytes of this process's memory at `ptr` (for example a MAP_SHARED view of a
    /// memfd the guest also maps) become a GPU buffer, without a copy. `ptr` and `size` must be page aligned
    /// (4 KiB); otherwise nothing is sent and `ptr` is not used. Needs a kernel built with SUPPORT_WRAP_EXTMEM; on
    /// another kernel the call fails and the device is poisoned, so probe it on a connection of its own.
    ///
    /// # Safety
    /// The GPU reads and writes `ptr..ptr + size` behind the compiler's back. The caller must make sure that:
    /// - the range is a live mapping of this process (a mapping of its own, such as an mmap of a memfd, not
    ///   memory owned by a Rust object);
    /// - it is not unmapped, remapped or reused until the returned [`Buffer`] is dropped and, if the [`Device`]
    ///   gets poisoned (then the buffer's drop frees nothing and the kernel keeps its pin), until the `Device`
    ///   is dropped or closed;
    /// - no Rust reference (`&`/`&mut`) to the range exists while a GPU job that may write it can run; read it
    ///   with raw pointers (volatile) after the fence and the cache operation.
    pub unsafe fn wrap_host(&self, place: Place, ptr: *mut u8, size: u64, flags: u64) -> Result<Buffer<'_>> {
        let addr = ptr as u64;
        if addr == 0 || !addr.is_multiple_of(PAGE) {
            return Err(Error::Input(format!("host address {addr:#x} is not page aligned")));
        }
        self.map_outside(place, size, flags, flags, || {
            let mut o = abi::OutHandle::default();
            self.dev.call(&abi::WRAP_EXT_MEM, &abi::InWrapExtMem { cpu_va: addr, flags, size }, &mut o)?;
            Ok((o.h, size))
        })
    }

    /// [`MemContext::wrap_host`] for memory the GPU only reads: the memory is made as there, and mapped (6.16) without [`GPU_WRITEABLE`]. A job that writes there does not reach the pages: by TI's
    /// header "omitting this flag causes a read-only mapping". The vendor does it with this call (0x331, 1,388 times in 384 captures), and with 6.33 on memory that was itself made with 0x1833 (0x301, 778 times), as
    /// [`crate::TextureStateHeap`] does. That a write faults is not shown.
    ///
    /// # Safety
    /// As [`MemContext::wrap_host`]; the CPU may write meanwhile, through raw pointers.
    pub unsafe fn wrap_host_to_read(&self, place: Place, ptr: *mut u8, size: u64, flags: u64) -> Result<Buffer<'_>> {
        let addr = ptr as u64;
        if addr == 0 || !addr.is_multiple_of(PAGE) {
            return Err(Error::Input(format!("host address {addr:#x} is not page aligned")));
        }
        self.map_outside(place, size, flags, flags & !GPU_WRITEABLE, || {
            let mut o = abi::OutHandle::default();
            self.dev.call(&abi::WRAP_EXT_MEM, &abi::InWrapExtMem { cpu_va: addr, flags, size }, &mut o)?;
            Ok((o.h, size))
        })
    }

    /// 11.0 PHYSMEMIMPORTDMABUF: a dma-buf fd becomes a GPU buffer of all its `size` bytes: 6.16 maps a PMR whole or not at all
    /// (devicemem_server.c `DevmemIntMapPMR`: PMR_LogicalSize == the reservation's length, else INVALID_PARAMS, 3: shadow125).
    /// Another size than the one the kernel reports for it is refused here, before 6.16. The caller keeps and closes `fd`.
    pub fn import_dmabuf(&self, place: Place, fd: i32, size: u64, flags: u64, name: &str) -> Result<Buffer<'_>> {
        if fd < 0 {
            return Err(Error::Input(format!("bad dma-buf fd {fd}")));
        }
        let mut annot = name.as_bytes().to_vec();
        annot.push(0);
        self.map_outside(place, size, flags, flags, || {
            let ii = abi::InImportDmaBuf { flags, name: annot.as_ptr() as u64, fd, name_size: annot.len() as u32 };
            let mut o = abi::OutImportDmaBuf::default();
            self.dev.call(&abi::IMPORT_DMABUF, &ii, &mut o)?;
            let (got, pmr) = (o.size, o.pmr);
            if got != size {
                self.dev.release(&abi::PMR_UNREF, pmr);
                return Err(Error::Input(format!("dma-buf holds {got:#x} bytes, {size:#x} wanted: it is mapped whole or not at all")));
            }
            Ok((pmr, got))
        })
    }
}

impl Buffer<'_> {
    /// The PMR handle.
    pub fn pmr(&self) -> u64 {
        self.pmr
    }

    /// 11.1 PHYSMEMEXPORTDMABUF: a dma-buf fd of this buffer's pages, for another process (ikernel) to mmap.
    /// The caller owns the fd; the pages live while either the fd or the buffer does.
    pub fn export_dmabuf(&self) -> Result<i32> {
        let mut o = abi::OutExportDmaBuf::default();
        self.mem.dev.call(&abi::EXPORT_DMABUF, &abi::InHandle { h: self.pmr }, &mut o)?;
        let fd = o.fd;
        if fd < 0 {
            return Err(Error::NoHandle("dma-buf fd"));
        }
        Ok(fd)
    }

    /// 13.1 CACHEOPEXEC on `len` bytes from `offset`. `cpu` is where this process maps the range (null if it
    /// does not); for a wrapped buffer pass the host address.
    pub fn cache_op(&self, op: CacheOp, cpu: *const u8, offset: u64, len: u64) -> Result<()> {
        if offset.checked_add(len).is_none_or(|e| e > self.size) {
            return Err(Error::BadRange { va: self.va + offset, size: len });
        }
        let ic = abi::InCacheOpExec { addr: cpu as u64, offset, size: len, pmr: self.pmr, op: op as u32 };
        self.mem.dev.call(&abi::CACHE_OP_EXEC, &ic, &mut abi::OutErr::default())
    }
}
