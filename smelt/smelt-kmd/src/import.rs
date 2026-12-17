//! Guest memory for one GPU job: a GPU address allocator ([`VaAllocator`]) and an import layer ([`Imports`]) over
//! [`MemContext::wrap_host`] (22.0 PHYSMEMWRAPEXTMEM, pvr/MEMSHARE-NOTES.md section 6).
//!
//! - Sub-page buffers: a range is widened to whole pages; the GPU address of the buffer itself is the wrap's
//!   address plus the in-page offset ([`Slice::gpu`]).
//! - One wrap per region: a range inside pages already wrapped by this `Imports` reuses that wrap. A range that
//!   only overlaps one is refused (wrap the union first: [`merge_pages`], [`Imports::import_all`]).
//! - Caches: [`Imports::clean_all`] (13.1 op 1) before the kick, [`Imports::invalidate_all`] (13.1 op 2) after
//!   the fence and before the CPU reads. The invalidate is required [meas: wrap-fill-noinv saw 992 of 1024 words
//!   stale]; the clean is accepted, whether it is needed was not measured.
//! - Lifetime: the wraps live as long as the `Imports`. Keep it alive until the job's fence has signalled. After a
//!   fence that did not signal the device is poisoned and the drops free nothing; the caller must then also keep
//!   the host memory mapped for good (and not close the device).

use crate::{Buffer, CacheOp, Error, MemContext, Place, Result};

const PAGE: u64 = 0x1000;

/// Flags of every measured wrap (memprobe `WRAP_FLAGS`, wrap-anon / wrap-fill PASS): GPU and CPU read/write
/// (0x33) and bits 11-12 (0x1800). CONSTANT: the meaning of 0x1800 is not decoded; it is what the passing runs sent.
pub const WRAP_FLAGS: u64 = 0x1833;

/// GPU address window of the general heap (heap 1, 0x80_0000_0000) that the allocator hands out. CONSTANT: chosen
/// far above every fixed address of rawtri's layout (all below 0x80_0100_0000), 1 GiB.
pub const GUEST_WINDOW: (u64, u64) = (0x80_4000_0000, 0x80_8000_0000);

/// Page-aligned first-fit allocator of GPU addresses in `[base, end)`.
#[derive(Debug, Clone)]
pub struct VaAllocator {
    base: u64,
    end: u64,
    /// (start, end), sorted.
    used: Vec<(u64, u64)>,
}

impl VaAllocator {
    /// `base` and `end` are rounded inwards to pages.
    pub fn new(base: u64, end: u64) -> VaAllocator {
        VaAllocator { base: base.div_ceil(PAGE) * PAGE, end: end / PAGE * PAGE, used: Vec::new() }
    }
    /// `size` rounded up to pages, at the first free address aligned to `align` (at least a page).
    pub fn alloc(&mut self, size: u64, align: u64) -> Option<u64> {
        if size == 0 {
            return None;
        }
        let size = size.checked_next_multiple_of(PAGE)?;
        let align = align.max(PAGE).checked_next_power_of_two()?;
        let up = |x: u64| x.checked_next_multiple_of(align);
        let mut at = up(self.base)?;
        for &(s, e) in &self.used {
            if e <= at {
                continue;
            }
            if s >= at.checked_add(size)? {
                break;
            }
            at = up(e)?;
        }
        if at.checked_add(size)? > self.end {
            return None;
        }
        let i = self.used.partition_point(|r| r.0 < at);
        self.used.insert(i, (at, at + size));
        Some(at)
    }
    /// Gives back the range that starts at `va`; false if none does.
    pub fn free(&mut self, va: u64) -> bool {
        let n = self.used.len();
        self.used.retain(|r| r.0 != va);
        n != self.used.len()
    }
    /// Ranges in use.
    pub fn used(&self) -> &[(u64, u64)] {
        &self.used
    }
}

/// `[addr, addr + len)` widened to whole pages: (page start, page-rounded length). None for an empty range or an
/// overflow.
pub fn page_span(addr: u64, len: u64) -> Option<(u64, u64)> {
    if len == 0 {
        return None;
    }
    let start = addr / PAGE * PAGE;
    let end = addr.checked_add(len)?.checked_next_multiple_of(PAGE)?;
    Some((start, end - start))
}

/// Host ranges (address, length) widened to pages, sorted, and merged where they overlap or touch: what to wrap so
/// that every range is inside one wrap. Empty ranges are dropped.
pub fn merge_pages(ranges: &[(u64, u64)]) -> Vec<(u64, u64)> {
    let mut v: Vec<(u64, u64)> = ranges.iter().filter_map(|&(a, n)| page_span(a, n)).map(|(s, n)| (s, s + n)).collect();
    v.sort_unstable();
    let mut out: Vec<(u64, u64)> = Vec::new();
    for (s, e) in v {
        match out.last_mut() {
            Some(last) if s <= last.1 => last.1 = last.1.max(e),
            _ => out.push((s, e)),
        }
    }
    out.into_iter().map(|(s, e)| (s, e - s)).collect()
}

/// Where an imported range is: its GPU address and its host address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slice {
    /// GPU address of the first byte of the range (not of its page).
    pub gpu: u64,
    pub host: *mut u8,
    pub len: u64,
    /// Index of the wrap that holds it, in import order.
    pub region: usize,
}

struct Region<'m> {
    host: u64,
    len: u64,
    buf: Buffer<'m>,
    /// GPU address from the allocator (given back on drop), or None for a fixed address.
    allocated: Option<u64>,
}

/// The guest memory one job uses. Wraps are dropped in reverse import order, then their addresses are given back.
pub struct Imports<'m> {
    mem: &'m MemContext<'m>,
    alloc: VaAllocator,
    regions: Vec<Region<'m>>,
    flags: u64,
}

impl<'m> Imports<'m> {
    /// Addresses come from `window` (in an open heap, usually [`GUEST_WINDOW`]); every wrap gets `flags`.
    pub fn new(mem: &'m MemContext<'m>, window: (u64, u64), flags: u64) -> Imports<'m> {
        Imports { mem, alloc: VaAllocator::new(window.0, window.1), regions: Vec::new(), flags }
    }

    fn find(&self, start: u64, len: u64) -> Result<Option<usize>> {
        let end = start + len;
        for (i, r) in self.regions.iter().enumerate() {
            if start >= r.host && end <= r.host + r.len {
                return Ok(Some(i));
            }
            if start < r.host + r.len && r.host < end {
                return Err(Error::Input(format!("host range {start:#x}+{len:#x} overlaps wrap {i} ({:#x}+{:#x}) without being inside it; \
                    wrap the union first (merge_pages)", r.host, r.len)));
            }
        }
        Ok(None)
    }

    fn slice(&self, i: usize, ptr: *mut u8, len: u64) -> Slice {
        let r = &self.regions[i];
        Slice { gpu: r.buf.va() + (ptr as u64 - r.host), host: ptr, len, region: i }
    }

    /// `len` bytes at `ptr`: reused from an earlier wrap that holds their pages, or wrapped (whole pages) at an
    /// address of the window.
    ///
    /// # Safety
    /// As [`MemContext::wrap_host`], for the pages that hold the range: a live mapping of this process (not memory
    /// a Rust object owns), not unmapped or reused until this `Imports` is dropped (for good after a poison), and
    /// read only through raw pointers after the fence and [`Imports::invalidate_all`].
    pub unsafe fn import(&mut self, ptr: *mut u8, len: u64) -> Result<Slice> {
        let (start, n) = page_span(ptr as u64, len).ok_or_else(|| Error::Input(format!("empty or overflowing host range {ptr:p}+{len:#x}")))?;
        if let Some(i) = self.find(start, n)? {
            return Ok(self.slice(i, ptr, len));
        }
        let va = self.alloc.alloc(n, PAGE).ok_or(Error::NoSpace { heap: 1, size: n })?;
        // SAFETY: the caller's contract, for the whole pages.
        match unsafe { self.mem.wrap_host(Place::At(va), start as *mut u8, n, self.flags) } {
            Ok(buf) => {
                self.regions.push(Region { host: start, len: n, buf, allocated: Some(va) });
                Ok(self.slice(self.regions.len() - 1, ptr, len))
            }
            Err(e) => {
                self.alloc.free(va);
                Err(e)
            }
        }
    }

    /// As [`Imports::import`], with the pages placed so that `ptr` is at GPU address `gpu` (a fixed layout). `gpu`
    /// and `ptr` must have the same offset in their page, and the range must not be wrapped already.
    ///
    /// # Safety
    /// As [`Imports::import`].
    pub unsafe fn import_at(&mut self, gpu: u64, ptr: *mut u8, len: u64) -> Result<Slice> {
        if gpu % PAGE != ptr as u64 % PAGE {
            return Err(Error::Input(format!("GPU address {gpu:#x} and host address {ptr:p} differ in their page offset")));
        }
        let (start, n) = page_span(ptr as u64, len).ok_or_else(|| Error::Input(format!("empty or overflowing host range {ptr:p}+{len:#x}")))?;
        if self.find(start, n)?.is_some() {
            return Err(Error::Input(format!("host range {ptr:p}+{len:#x} is already wrapped; a fixed address needs its own wrap")));
        }
        // SAFETY: the caller's contract, for the whole pages.
        let buf = unsafe { self.mem.wrap_host(Place::At(gpu / PAGE * PAGE), start as *mut u8, n, self.flags) }?;
        self.regions.push(Region { host: start, len: n, buf, allocated: None });
        Ok(self.slice(self.regions.len() - 1, ptr, len))
    }

    /// Imports every range, merged first ([`merge_pages`]) so that each region is wrapped once. Slices come back in
    /// the order of `ranges`.
    ///
    /// # Safety
    /// As [`Imports::import`], for every range.
    pub unsafe fn import_all(&mut self, ranges: &[(*mut u8, u64)]) -> Result<Vec<Slice>> {
        let plain: Vec<(u64, u64)> = ranges.iter().map(|&(p, n)| (p as u64, n)).collect();
        for (s, n) in merge_pages(&plain) {
            // SAFETY: the caller's contract; the merged span is the union of whole pages of the caller's ranges.
            unsafe { self.import(s as *mut u8, n) }?;
        }
        // SAFETY: as above; every range is now inside one wrap, so nothing new is wrapped.
        ranges.iter().map(|&(p, n)| unsafe { self.import(p, n) }).collect()
    }

    /// Number of wraps.
    pub fn len(&self) -> usize {
        self.regions.len()
    }
    pub fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }
    /// The buffer of wrap `i`.
    pub fn buffer(&self, i: usize) -> Option<&Buffer<'m>> {
        self.regions.get(i).map(|r| &r.buf)
    }

    fn cache_all(&self, op: CacheOp) -> Result<()> {
        for r in &self.regions {
            r.buf.cache_op(op, r.host as *const u8, 0, r.len)?;
        }
        Ok(())
    }
    /// 13.1 op 1 on every wrap: before the kick, after the CPU's last write.
    pub fn clean_all(&self) -> Result<()> {
        self.cache_all(CacheOp::Clean)
    }
    /// 13.1 op 2 on every wrap: after the fence, before the CPU reads what the GPU wrote.
    pub fn invalidate_all(&self) -> Result<()> {
        self.cache_all(CacheOp::Invalidate)
    }
}

impl Drop for Imports<'_> {
    fn drop(&mut self) {
        while let Some(r) = self.regions.pop() {
            let va = r.allocated;
            drop(r.buf);
            if let Some(va) = va {
                self.alloc.free(va);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocator_first_fit_and_reuse() {
        let mut a = VaAllocator::new(0x1_0000, 0x1_8000);
        assert_eq!(a.alloc(1, 0), Some(0x1_0000));
        assert_eq!(a.alloc(0x1001, 0), Some(0x1_1000));
        assert_eq!(a.alloc(0x1000, 0x4000), Some(0x1_4000));
        assert_eq!(a.alloc(0x1000, 0), Some(0x1_3000));
        assert_eq!(a.alloc(0x4000, 0), None);
        assert!(a.free(0x1_1000));
        assert!(!a.free(0x1_1000));
        assert_eq!(a.alloc(0x2000, 0), Some(0x1_1000));
        assert_eq!(a.alloc(0, 0), None);
    }

    #[test]
    fn page_spans_and_merging() {
        assert_eq!(page_span(0x1234, 0x10), Some((0x1000, 0x1000)));
        assert_eq!(page_span(0x1ff8, 0x10), Some((0x1000, 0x2000)));
        assert_eq!(page_span(0x2000, 0x1000), Some((0x2000, 0x1000)));
        assert_eq!(page_span(0x2000, 0), None);
        assert_eq!(page_span(u64::MAX - 4, 0x10), None);
        // Two sub-page ranges in one page, one touching the next page, one apart.
        let m = merge_pages(&[(0x5010, 8), (0x1100, 0x10), (0x1800, 0x900), (0x2000, 4), (0x1f00, 0)]);
        assert_eq!(m, vec![(0x1000, 0x2000), (0x5000, 0x1000)]);
    }
}
