//! The texture-state heap (pvr/TEXTURE-NOTES 11.1, 12.2-12.3, 13): image entries at 0xf000000000 + 16 x index from
//! 0xf000010000 up (reservation page 0), sampler entries from 0xf04000fff0 down (page 0x3ffff). As the vendor: 6.31
//! reserves 0xf000010000 + 1 GiB in heap 12, each page is a 'image_state[?:?]' PMR with flags 0x1833 mapped by 6.33.
//! Packets equal to the vendor's (k00L/k02L), sent on the phone by rawtex (q1-q7 PASS).
//!
//! 0x1833 is CPU_CACHE_INCOHERENT and the GPU does not snoop the CPU cache here: every write is followed by a 13.1
//! clean of its page inside [`TextureStateHeap::write`], so no caller can forget it (o3/p1 drew nothing without it).
//! Nothing releases the reservation: its 6.34/6.32 packets were never captured, so the heap, its two PMRs, heap 12
//! and the memory context are left to the disconnect (as the vendor does).

use crate::mem::CacheOp;
use crate::{abi, Error, MemContext, Result};

pub const BASE: u64 = 0xf0_0001_0000;
pub const SIZE: u64 = 0x4000_0000;
/// Page indices in the reservation: images (0xf000010000) and samplers (0xf04000f000).
pub const IMAGE_PAGE: u32 = 0;
pub const SAMPLER_PAGE: u32 = 0x3ffff;
const PMR_FLAGS: u64 = 0x1833;
const ANNOT: &str = "image_state[?:?]";
const HEAP: u32 = 12;

struct Page {
    index: u32,
    pmr: u64,
    cpu: *mut u8,
}

pub struct TextureStateHeap<'m> {
    mem: &'m MemContext<'m>,
    res: u64,
    pages: [Page; 2],
}

impl<'m> TextureStateHeap<'m> {
    /// Heap 12 must be open in `mem`. Order as the vendor: 6.31, then per page 6.8, CPU map, 6.33 (sampler page first).
    pub fn new(mem: &'m MemContext<'m>) -> Result<Self> {
        let dev = mem.device();
        let heap = mem.heap_handle_kept(HEAP).ok_or(Error::NoHeap(HEAP as u64))?;
        let mut oh = abi::OutHandle::default();
        dev.call(&abi::RESERVE_RANGE, &abi::InReserveRange { base: BASE, size: SIZE, heap }, &mut oh)?;
        let mut t = TextureStateHeap { mem, res: oh.h, pages: [Page { index: SAMPLER_PAGE, pmr: 0, cpu: std::ptr::null_mut() },
            Page { index: IMAGE_PAGE, pmr: 0, cpu: std::ptr::null_mut() }] };
        for p in t.pages.iter_mut() {
            let mut annot = ANNOT.as_bytes().to_vec();
            annot.push(0);
            let map_table = [0u32; 1];
            let ia = abi::InAlloc { flags: PMR_FLAGS, size: 0x1000, map_table: map_table.as_ptr() as u64, annot: annot.as_ptr() as u64,
                annot_len: annot.len() as u32, log2_page: 12, n_phys: 1, n_virt: 1, pdump: 0, pid: std::process::id() };
            let mut oa = abi::OutAlloc::default();
            dev.call(&abi::PMR_NEW_RAM, &ia, &mut oa)?;
            p.pmr = oa.pmr;
            p.cpu = dev.transport().map(p.pmr, 0x1000).map_err(|errno| Error::Os { what: "mmap", errno })?;
            let im = abi::InMapPages { flags: 0x301, pmr: p.pmr, res: t.res, count: 1, pmr_page: 0, index: p.index };
            dev.call(&abi::MAP_PAGES, &im, &mut abi::OutErr::default())?;
        }
        Ok(t)
    }

    fn page_of(&self, va: u64, n: usize) -> Option<(&Page, usize)> {
        let end = va.checked_add(4 * n as u64)?;
        self.pages.iter().find_map(|p| {
            let b = BASE + p.index as u64 * 0x1000;
            (va >= b && end <= b + 0x1000 && va % 4 == 0).then(|| (p, ((va - b) / 4) as usize))
        })
    }

    /// Writes words at a GPU address inside one of the two pages, then cleans that page (13.1 op 1).
    pub fn write(&self, va: u64, words: &[u32]) -> Result<()> {
        let (p, at) = self.page_of(va, words.len()).ok_or(Error::BadRange { va, size: 4 * words.len() as u64 })?;
        for (k, w) in words.iter().enumerate() {
            // SAFETY: in bounds of the live 4 KiB mapping (page_of checked).
            unsafe { (p.cpu as *mut u32).add(at + k).write_volatile(*w) };
        }
        std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
        let ic = abi::InCacheOpExec { addr: p.cpu as u64, offset: 0, size: 0x1000, pmr: p.pmr, op: CacheOp::Clean as u32 };
        self.mem.device().call(&abi::CACHE_OP_EXEC, &ic, &mut abi::OutErr::default())
    }

    /// Reads one word back (CPU view).
    pub fn read(&self, va: u64) -> Option<u32> {
        let (p, at) = self.page_of(va, 1)?;
        // SAFETY: in bounds of the live mapping.
        Some(unsafe { (p.cpu as *const u32).add(at).read_volatile() })
    }

    /// GPU address of image entry `index` (0x1000 up) and sampler entry `index` (0x04000ffe down).
    pub fn entry_va(index: u32) -> u64 {
        0xf0_0000_0000 + 16 * index as u64
    }
}

impl Drop for TextureStateHeap<'_> {
    fn drop(&mut self) {
        for p in &self.pages {
            if !p.cpu.is_null() {
                // SAFETY: from map() in new(); not used afterwards.
                unsafe { self.mem.device().transport().unmap(p.cpu, 0x1000) };
            }
        }
        // No release calls: see the module comment (left to the disconnect).
    }
}
