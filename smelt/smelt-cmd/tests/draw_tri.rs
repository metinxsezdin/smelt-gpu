//! `draw` (built commands) at 32x32 with the defaults must do exactly what smelt-kmd's `tri` (replayed commands)
//! does: the same packets (handles compared), the same bytes behind the command pointers of 130.13, 130.10 and
//! 137.4, and the same contents of every CPU-mapped buffer at the kick and when it is unmapped.
//!
//! Needs tri.cmd and tri_va.bin in $SMELT_TRI_DATA (vendor data, never in the repository); skipped otherwise.

#[allow(dead_code, clippy::all)]
mod tri {
    include!("../../smelt-kmd/examples/tri.rs");
}
#[allow(dead_code)]
mod draw {
    include!("../examples/draw.rs");
}

use smelt_kmd::abi::{self, Call, DrmVersion, InRender, InRenderCtx, InTransferSubmit};
use smelt_kmd::transport::Errno;
use smelt_kmd::{Packet, Recorder, Transport};
use std::cell::RefCell;
use std::mem::offset_of;
use std::path::PathBuf;
use std::rc::Rc;

/// What a run did, beyond the packets: command bytes, and buffer contents (pmr, bytes) at the kick and at unmap.
#[derive(Default, PartialEq, Debug)]
struct Seen {
    cmds: Vec<(String, Vec<u8>)>,
    at_kick: Vec<(u64, Vec<u8>)>,
    at_unmap: Vec<(u64, Vec<u8>)>,
}

/// A Recorder that also reads what the packets point to.
struct Deep {
    inner: Recorder,
    seen: Rc<RefCell<Seen>>,
    maps: RefCell<Vec<(usize, usize, u64)>>, // ptr, size, pmr
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
/// # Safety: `p` points at `n` readable bytes (the caller's command, alive during the bridge call).
unsafe fn copy(p: u64, n: u32) -> Vec<u8> {
    if p == 0 {
        return Vec::new();
    }
    unsafe { std::slice::from_raw_parts(p as *const u8, n as usize).to_vec() }
}

impl Deep {
    fn snapshot(&self) -> Vec<(u64, Vec<u8>)> {
        // SAFETY: every entry is a live mapping made by map() and not yet unmapped.
        self.maps.borrow().iter().map(|&(p, n, pmr)| (pmr, unsafe { copy(p as u64, n as u32) })).collect()
    }
}

impl Transport for Deep {
    fn drm_version(&self, v: &mut DrmVersion) -> Result<(), Errno> {
        self.inner.drm_version(v)
    }
    fn bridge(&self, call: &Call, input: &[u8], output: &mut [u8]) -> Result<(), Errno> {
        let mut s = self.seen.borrow_mut();
        // SAFETY: the pointers in these inputs point at the caller's command bytes, alive during the call.
        unsafe {
            match (call.group, call.func) {
                (130, 13) => {
                    s.cmds.push(("ctxF".into(), copy(u64_at(input, offset_of!(InRenderCtx, frag)), u32_at(input, offset_of!(InRenderCtx, frag_size)))));
                    s.cmds.push(("ctxG".into(), copy(u64_at(input, offset_of!(InRenderCtx, geom)), u32_at(input, offset_of!(InRenderCtx, geom_size)))));
                }
                (130, 10) => {
                    s.cmds.push(("TA".into(), copy(u64_at(input, offset_of!(InRender, cmd_ta)), u32_at(input, offset_of!(InRender, size_ta)))));
                    s.cmds.push(("3D".into(), copy(u64_at(input, offset_of!(InRender, cmd_3d)), u32_at(input, offset_of!(InRender, size_3d)))));
                    s.at_kick = self.snapshot();
                }
                (137, 4) => {
                    s.cmds.push(("TDM".into(), copy(u64_at(input, offset_of!(InTransferSubmit, fw_cmd)), u32_at(input, offset_of!(InTransferSubmit, cmd_size)))));
                }
                _ => {}
            }
        }
        drop(s);
        self.inner.bridge(call, input, output)
    }
    fn map(&self, pmr: u64, size: usize) -> Result<*mut u8, Errno> {
        let p = self.inner.map(pmr, size)?;
        self.maps.borrow_mut().push((p as usize, size, pmr));
        Ok(p)
    }
    unsafe fn unmap(&self, ptr: *mut u8, size: usize) {
        let mut m = self.maps.borrow_mut();
        if let Some(i) = m.iter().position(|e| e.0 == ptr as usize) {
            let (p, n, pmr) = m.remove(i);
            // SAFETY: still mapped (unmapped just below).
            self.seen.borrow_mut().at_unmap.push((pmr, unsafe { copy(p as u64, n as u32) }));
        }
        drop(m);
        // SAFETY: forwarded unchanged from the caller.
        unsafe { self.inner.unmap(ptr, size) }
    }
    fn open_timeline(&self, name: &[u8; 32]) -> Result<i32, Errno> {
        self.inner.open_timeline(name)
    }
    fn poll(&self, fd: i32, timeout_ms: i32) -> Result<bool, Errno> {
        self.inner.poll(fd, timeout_ms)
    }
    fn close(&self, fd: i32) {
        self.inner.close(fd)
    }
}

type Log = Rc<RefCell<Vec<Packet>>>;

fn deep() -> (Box<Deep>, Log, Rc<RefCell<Seen>>) {
    let inner = Recorder::new(false);
    let pk = inner.packets.clone();
    let seen = Rc::new(RefCell::new(Seen::default()));
    (Box::new(Deep { inner, seen: seen.clone(), maps: RefCell::default() }), pk, seen)
}

#[test]
fn draw_32_equals_tri() {
    let Some(data) = std::env::var_os("SMELT_TRI_DATA").map(PathBuf::from) else {
        eprintln!("SKIP: set SMELT_TRI_DATA to the folder with tri.cmd and tri_va.bin (vendor data, not in the repo)");
        return;
    };
    if !data.join("tri.cmd").is_file() || !data.join("tri_va.bin").is_file() {
        eprintln!("SKIP: no tri.cmd / tri_va.bin in {}", data.display());
        return;
    }
    let (t, tp, ts) = deep();
    tri::run(t, &data, 0xff00_00ff, 0).expect("tri");
    let (d, dp, dseen) = deep();
    let o = draw::run(d, &data, &draw::Opts::default()).expect("draw");
    println!("draw: built blocks changed {} input words (expected 0 at 32x32 defaults)", o.built_changed);
    assert_eq!(o.built_changed, 0);

    let (tp, dp) = (tp.borrow(), dp.borrow());
    assert_eq!(tp.len(), dp.len(), "packet count");
    for (i, (a, b)) in tp.iter().zip(dp.iter()).enumerate() {
        let same = a.group == b.group && a.func == b.func && a.out_size == b.out_size
            && abi::mask_packet(a.group, a.func, &a.input, false) == abi::mask_packet(b.group, b.func, &b.input, false);
        assert!(same, "packet #{i} differs\n tri:  {}\n draw: {}", a.line(), b.line());
    }
    let (ts, ds) = (ts.borrow(), dseen.borrow());
    assert_eq!(ts.cmds.len(), 5);
    for (a, b) in ts.cmds.iter().zip(&ds.cmds) {
        assert_eq!(a.0, b.0);
        assert!(a.1 == b.1, "{} command bytes differ", a.0);
    }
    assert_eq!(ts.at_kick.len(), ds.at_kick.len(), "mapped buffers at the kick");
    for (a, b) in ts.at_kick.iter().zip(&ds.at_kick) {
        assert!(a == b, "buffer pmr {:#x} differs at the kick", a.0);
    }
    assert_eq!(ts.at_unmap.len(), ds.at_unmap.len(), "unmapped buffers");
    for (a, b) in ts.at_unmap.iter().zip(&ds.at_unmap) {
        assert!(a == b, "buffer pmr {:#x} differs at unmap", a.0);
    }
    let bytes: usize = ts.at_kick.iter().map(|x| x.1.len()).sum();
    println!("equal: {} packets, {} command blobs, {} buffers ({} bytes) at the kick, {} at unmap",
        tp.len(), ts.cmds.len(), ts.at_kick.len(), bytes, ts.at_unmap.len());
}

/// The pixel rule of `draw` gives captri's counts (runs.txt of the captures: covered / edge pixels). No data needed.
#[test]
fn pixel_rule_matches_captri() {
    for (size, tris, covered, edge) in [(32, 1, 112, 32), (64, 1, 480, 64), (32, 7, 40, 224)] {
        let d = draw::Opts { size, tris, ..Default::default() }.desc();
        let (mut c, mut e) = (0, 0);
        for y in 0..size {
            for x in 0..size {
                match draw::classify(&d, x as f32 + 0.5, y as f32 + 0.5) {
                    Some(true) => c += 1,
                    None => e += 1,
                    Some(false) => {}
                }
            }
        }
        assert_eq!((c, e), (covered, edge), "size {size}, {tris} triangles");
    }
}
