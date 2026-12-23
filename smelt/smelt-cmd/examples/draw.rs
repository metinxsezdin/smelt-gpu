// draw: clear + N triangles into a W x H colour target (optimal or linear, RGBA8 or BGRA8), with the commands built
// by smelt-cmd from named fields; then a 137.4 copy to a linear buffer and a check of every pixel that is not on a
// triangle edge. A linear target is also read directly from its memory after the render fence and checked on its own.
//
//   draw [--dry] [--dir DIR] [--size N | --width W --height H] [--linear] [--bgra8] [--keeplayout] [--force]
//        [--tris N] [--colour ABGR_HEX] [--shift PIXELS]
//
// DIR (default .) holds rawtri's 32x32 tri.cmd and tri_va.bin (pvr/tools/mktri.py): the caller's programs, context
// words and buffers, vendor data never in the repository. Every other size, tiling and format is computed here
// from it (TARGET-NOTES.md section 6): buffers and pointers move to the vendor layout of the target, then the
// TA/3D/TDM commands, context data, constants, VDM stream, FBC entry (optimal only), state record, image states and
// USC words are built and written over the input; `BUILT` reports how many input words changed.
// --keeplayout: keep the 32x32 addresses (only targets whose image and readback fit them, e.g. 32x32 linear).
// 32x32 with the defaults sends exactly the packets and buffer contents of smelt-kmd's `tri` (test draw_tri).
// Tile counts and linear sizes no capture measured are refused unless --force. --dry: no driver, prints the packets.
// Run on the phone only with iOS shut down. Kernel driver 26.1.6967606 only.

use smelt_cmd::snap::Snapshot;
use smelt_cmd::{Desc, Draw, Format, Layout, Target, Tiling};
use smelt_kmd::{Buffer, BufferSet, Device, Error, FreeList, HwrtSet, MemContext, Place, RenderContext, RenderContextDesc,
    RenderKick, Result, SyncBlock, Timeline, TransferContext, Transport, Update};
use std::path::Path;

const VA_SPILL: u64 = 0x80_0012_3000;
const Z: u64 = 0x8000_0000; // ZERO_ON_ALLOC
const SUB: &str = "PMR sub-allocated";
const WAIT_MS: i32 = 2000;
const PM_FLAGS: u64 = 0x40_0400_4103;
const PM: &str = "PMFreeListAndStateBuffer";
const PM_FL: [u64; 3] = [0xfa_4004_1000, 0xfa_4004_2000, 0xfa_4004_3000];
const PM_ML: [u64; 3] = [0xfa_0000_0000, 0xfa_0000_4000, 0xfa_0000_7000];
const PM_ST: [u64; 3] = [0xfa_0000_3000, 0xfa_0000_6000, 0xfa_0000_9000];
const TAIL_PTR: [u64; 3] = [0x80_0002_0400, 0x80_0002_0b00, 0x80_0002_0e00]; // CAPTURE: 130.11 tail pointer arrays

/// What to draw.
#[derive(Clone, Debug)]
pub struct Opts {
    pub width: u32,
    pub height: u32,
    pub linear: bool,
    pub bgra8: bool,
    pub keep_layout: bool,
    pub force: bool,
    pub tris: u32,
    pub colour: u32,
    pub shift: i32,
}

impl Default for Opts {
    fn default() -> Self {
        Opts { width: 32, height: 32, linear: false, bgra8: false, keep_layout: false, force: false, tris: 1, colour: Desc::RED, shift: 0 }
    }
}

impl Opts {
    pub fn target(&self) -> Target {
        Target {
            width: self.width,
            height: self.height,
            tiling: if self.linear { Tiling::Linear } else { Tiling::Optimal },
            format: if self.bgra8 { Format::Bgra8 } else { Format::Rgba8 },
        }
    }
    pub fn desc(&self) -> Result<Desc> {
        let t = self.target();
        let mut d = Desc::new(t);
        if self.keep_layout {
            d.layout = Layout::keep(&t).ok_or_else(|| input(format!("--keeplayout: a {}x{} {:?} target does not fit the 32x32 windows",
                t.width, t.height, t.tiling)))?;
        }
        d.force = self.force;
        let dx = self.shift as f32 * 2.0 / self.width as f32;
        let c = Draw::BASE_CORNERS.map(|[x, y]| [x + dx, y]);
        d.draws = vec![Draw::triangles(self.tris, c, self.colour)];
        Ok(d)
    }
}

/// One pixel check.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Check {
    pub ok: u32,
    pub bad: u32,
    pub edge: u32,
}

impl Check {
    pub fn pass(&self) -> bool {
        self.bad == 0
    }
}

/// What the run saw.
#[derive(Debug, Default)]
pub struct Outcome {
    pub built_changed: usize,
    /// Input words moved by the relocation to the target's layout (0 at 32x32 optimal).
    pub relocated: usize,
    pub image_words_changed: u32,
    /// The vendor-style copy (137.4) to the readback buffer.
    pub copy: Check,
    pub written_outside: u32,
    /// Linear targets: the image memory read directly after the render fence.
    pub direct: Option<Check>,
}

impl Outcome {
    pub fn pass(&self) -> bool {
        self.copy.pass() && self.written_outside == 0 && self.direct.is_none_or(|c| c.pass())
    }
}

fn input(e: impl std::fmt::Display) -> Error {
    Error::Input(e.to_string())
}
fn bytes(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// Buffers the CPU cannot read (not in tri_va.bin), as rawtri allocates them; the image, vertex and readback
/// buffers follow the layout of the size.
fn hidden(d: &Desc) -> Vec<(u64, u64, u64, &'static str)> {
    let l = &d.layout;
    let mut v: Vec<(u64, u64, u64, &str)> = vec![
        (0x80_0002_3000, 0x1000, Z | 0x303, SUB), (0x80_0002_4000, 0x19000, Z | 0x303, SUB), (0x80_0003_d000, 0x19000, Z | 0x303, SUB),
        (0x80_0005_6000, 0x1000, Z | 0x3, SUB), (0x80_0005_7000, 0x19000, Z | 0x303, SUB), (0x80_0007_0000, 0x19000, Z | 0x303, SUB),
        (0x80_0008_9000, 0x19000, Z | 0x303, SUB), (0x80_000a_2000, 0x19000, Z | 0x303, SUB), (0x80_000b_b000, 0x1000, Z | 0x3, SUB),
        (0xeb_0000_0000, 0x1000, Z | 0x303, SUB), // geometry context data points here
        (0x80_000b_c000, 0x19000, Z | 0x303, SUB), (0x80_000d_5000, 0x19000, Z | 0x303, SUB), (0x80_000e_e000, 0x19000, Z | 0x303, SUB),
        (0x80_0010_7000, 0x19000, Z | 0x303, SUB), // TA +0x48/+0x50 and 3D +0x98.. point here
        (0x80_0012_2000, 0x1000, 0x0500_0000_0000_0103, SUB), // TA +0x10, 3D +0x90; exact vendor flags
    ];
    // Linear: the image is read by the CPU, so it gets the cache mode of the vendor's host-visible linear image
    // (s09: flags ...0x33, GPU and CPU uncached write-combined, pvrsrv_memallocflags.h bits 8-10 and 11-13 zero),
    // the same as our readback buffer. 0x333 (optimal, as rawtri) is GPU cache-incoherent, CPU uncached WC.
    let image_flags = if d.target.linear() { Z | 0x33 } else { Z | 0x333 };
    v.push((l.image, l.image_size, image_flags, "rawtri colour"));
    // No SPM buffer here: the phone-proven tri/draw runs (golden32/64, tri.cmd) allocate none, and an extra entry
    // shifts hid[] indices (readback) and adds 4 packets (draw_tri). pvrpresent allocates its own ("present SPM").
    v.push((l.vertex, 0x1000, Z | 0x333, "rawtri vertex"));
    v.push((l.readback, l.readback_size, Z | 0x33, "rawtri readback"));
    v.push((0xf0_0001_0000, 0x1000, Z | 0x333, "rawtri image_state"));
    // Large targets [fit cap16]: the buffer TA +0x10 / 3D +0x90 point to, and the unreferenced one after it.
    if l.ta_buf_size != 0 {
        v.push((l.ta_buf, l.ta_buf_size, 0x0500_0000_0000_0103, SUB));
    }
    if l.extra_size != 0 {
        v.push((l.extra, l.extra_size, Z | 0x333, SUB));
    }
    v
}

/// The whole run: connect, buffers, contexts, render, copy, check, clean-up in rawtri's order.
pub fn run(t: Box<dyn Transport>, dir: &Path, o: &Opts) -> Result<Outcome> {
    let d = o.desc()?;
    d.check().map_err(input)?;
    let mut snap = Snapshot::load_tri(dir).map_err(input)?;
    let base = Layout::vendor(&Target::new(32, 32));
    if !snap.is_baseline32() || !snap.bufs.iter().any(|b| b.va == base.consts) {
        return Err(input(format!("{} is not rawtri's 32x32 input (pvr/tools/mktri.py); other sizes are computed from it", dir.display())));
    }
    if snap.bufs.len() != 31 {
        return Err(input(format!("tri_va.bin must hold 31 buffers, has {}", snap.bufs.len())));
    }
    let relocated = snap.relocate(&base, &d.layout);
    if !d.target.fbc() {
        snap.remove(d.layout.fbc_table);
    }
    println!("TARGET {}x{} {:?} {:?}, image {:#x} ({:#x} bytes), readback {:#x}, constants {:#x}, TDM stream {:#x}; {relocated} input words relocated",
        d.width(), d.height(), d.target.tiling, d.target.format, d.layout.image, d.layout.image_size, d.layout.readback, d.layout.consts,
        d.layout.tdm_stream);
    // Everything but the run-time sync address is built now, so a bad input stops before any bridge call.
    // TA +0xa0 keeps the input's word until the kick (so BUILT counts only real changes).
    let sync_placeholder = snap.parts.get("TA").and_then(|w| w.get(0xa0 / 4)).copied().unwrap_or(0);
    // build.rs + pds.rs/fixed.rs (OWNBYTES-NOTES 4); SMELT_NEEDED_ONLY=1 clears all but the program ranges.
    let (_, p) = smelt_cmd::fixed::prepare(&mut snap, &d, sync_placeholder, smelt_cmd::fixed::needed_only_from_env()).map_err(input)?;
    let (n, changed) = (p.built_written, p.built_changed);
    println!("BUILT {n} words written, {changed} differ from the input (positions, colour, counts and run-time words are ours); \
        own {} differ, {} cleared", p.own_changed, p.cleared);
    let dev = Device::connect(t)?;
    let r = job(&dev, &d, &snap, changed).map(|mut o| {
        o.relocated = relocated;
        o
    });
    let c = dev.close();
    let out = r?;
    c.map(|_| out)
}

fn job(dev: &Device, d: &Desc, snap: &Snapshot, built_changed: usize) -> Result<Outcome> {
    let mem = MemContext::new(dev)?;
    for i in 0..16u32 {
        let h = mem.open_heap(i)?;
        if h.base != smelt_kmd::abi::HEAP_BASES[i as usize] {
            return Err(Error::HeapLayout { index: i, base: h.base });
        }
    }
    let bufs = BufferSet::new();
    let mut hid: Vec<&Buffer> = Vec::new();
    let hl = hidden(d);
    for &(va, size, flags, name) in &hl {
        hid.push(bufs.add(mem.alloc(Place::At(va), size, flags, name)?));
    }
    let (image, readback) = (hid[15], hid[17]);
    let pages: Vec<u32> = (1..=0x17f).collect();
    bufs.add(mem.alloc_sparse(Place::At(VA_SPILL), 0x24_0000, 0x40303, "Spill buffer", 0x240, &pages)?);
    for (k, b) in snap.bufs.iter().enumerate() {
        let size = 4 * b.words.len() as u64;
        if size & 0xfff != 0 || size > 0x10_0000 || b.flags & 0x30 != 0x30 {
            return Err(input(format!("tri_va.bin record {k}")));
        }
        let g = bufs.add(mem.alloc(Place::At(b.va), size, b.flags, SUB)?);
        let last = b.words[b.words.len() - 1];
        if !g.write_bytes(0, &bytes(&b.words)) || g.read(b.words.len() - 1) != Some(last) {
            return Err(input(format!("readback of prepared buffer {k}")));
        }
    }
    if d.target.fbc() {
        mem.invalidate_fbsc_table(1)?; // the vendor calls it for compressed targets only (not in s08, s14)
    }
    println!("ok {} hidden + 1 sparse + {} prepared buffers", hl.len(), snap.bufs.len());

    let (frag, geom) = (bytes(&snap.parts["ctxF"]), bytes(&snap.parts["ctxG"]));
    let rctx = RenderContext::new(&mem, &RenderContextDesc { priority: 1, flags: 0, frag_state: &frag, geom_state: &geom,
        max_3d_deadline_ms: 0xffff_ffff, max_ta_deadline_ms: 0xffff_ffff, ccb_size: 0 })?;
    let pm = BufferSet::new();
    let pm_global = pm.add(mem.alloc(Place::At(0xfa_4000_0000), 0x41000, PM_FLAGS, PM)?);
    let fl_global = FreeList::new(&mem, pm_global, None, 0x100, 0xd, 0x200, 0x10000)?;
    let mut sync: Option<SyncBlock> = None;
    let mut sets: Vec<HwrtSet> = Vec::new();
    for i in 0..3 {
        let fl_buf = pm.add(mem.alloc(Place::At(PM_FL[i]), 0x1000, PM_FLAGS, PM)?);
        let fl_local = FreeList::new(&mem, fl_buf, Some(&fl_global), 0, 0, 0x4a, 0x60)?;
        let ml = pm.add(mem.alloc(Place::At(PM_ML[i]), 0x2000, 0x400_0103, "MLIST")?);
        let st = pm.add(mem.alloc(Place::At(PM_ST[i]), 0x1000, 0x400_4103, "PMRenderStateBuffer")?);
        if sync.is_none() {
            sync = Some(SyncBlock::new(dev)?);
        }
        let s = sync.as_ref().ok_or(Error::NoHandle("sync block"))?;
        for k in 0..2 {
            s.set(i as u32 * 2 + k, 0)?;
        }
        sets.push(HwrtSet::new(&mem, ml, st, &TAIL_PTR[i..i + 1], fl_local, &fl_global)?);
    }
    let sync = sync.ok_or(Error::NoHandle("sync block"))?;

    let mut out = Outcome { built_changed, ..Outcome::default() };
    {
        let (tla, tl3) = (Timeline::new(dev, "rawtri-TA")?, Timeline::new(dev, "rawtri-3D")?);
        // TA +0xa0: the only run-time word, the firmware address of this set's sync prim.
        let ta = smelt_cmd::build::ta(d, sync.fw_addr() + 0x10);
        let (ta, d3) = (ta.bytes(), bytes(&snap.parts["3D"]));
        let (fta, f3d) = rctx.kick(&RenderKick { spill: None,
            hwrt: &sets[2], sync: &sync, update_ta: Update { offset: 0x10, value: 1 }, update_3d: Update { offset: 0x10, value: 2 },
            update_pr: Update { offset: 0x10, value: 1 }, cmd_ta: &ta, cmd_3d: &d3, ta_timeline: &tla, timeline_3d: &tl3, job_ref: 1,
        })?;
        fta.wait(WAIT_MS)?;
        f3d.wait(WAIT_MS)?;
        // The fence has signalled; order the reads after it. The mapping is uncached (see `hidden`): no cache op.
        std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
        let n = (d.layout.image_size / 4) as usize;
        out.image_words_changed = (0..n).filter(|&i| image.read(i).unwrap_or(0) != 0).count() as u32;
        println!("RENDER colour target words changed: {} of {n} (0 = the render wrote nothing)", out.image_words_changed);
        if d.target.linear() {
            let pitch = (d.target.row_pitch() / 4) as usize;
            let c = check(d, "DIRECT", |x, y| image.read(y * pitch + x));
            out.direct = Some(c);
        }
    }
    {
        let tl = Timeline::new(dev, "rawtri-TDM")?;
        let tctx = TransferContext::new(&mem, 1, 4, 0xffff_ffff, 0x10)?;
        for i in 0..(d.layout.readback_size / 4) as usize {
            readback.write(i, 0xdead_beef);
        }
        let f = tctx.submit(&bytes(&snap.parts["TDM"]), &tl, 4, 0x4000_0000, "TDM")?;
        f.wait(WAIT_MS)?;
        std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
        let w = d.width() as usize;
        out.copy = check(d, "COPY", |x, y| readback.read(y * w + x));
        let px = (d.width() * d.height()) as usize;
        out.written_outside = (px..(d.layout.readback_size / 4) as usize).filter(|&i| readback.read(i) != Some(0xdead_beef)).count() as u32;
        println!("RESULT-COPY {} ok={} bad={} edge={} written_outside={}", if out.copy.pass() && out.written_outside == 0 { "PASS" } else { "FAIL" },
            out.copy.ok, out.copy.bad, out.copy.edge, out.written_outside);
        if let Some(c) = out.direct {
            println!("RESULT-DIRECT {} ok={} bad={} edge={}", if c.pass() { "PASS" } else { "FAIL" }, c.ok, c.bad, c.edge);
            let verdict = match (c.pass(), out.copy.pass() && out.written_outside == 0) {
                (true, true) => "both agree",
                (true, false) => "image right, copy wrong: the 137.4 copy of a linear source (copy source state) is at fault",
                (false, true) => "copy right, direct read wrong: CPU view of the image (mapping, cache, row pitch), not the render",
                (false, false) => "both wrong: the render (target state, stride, USC words) is at fault",
            };
            println!("VERDICT {verdict}");
        }
    }
    while let Some(s) = sets.pop() {
        drop(s);
    }
    drop(sets);
    drop(fl_global);
    drop(rctx);
    drop(sync);
    drop(pm);
    drop(bufs);
    drop(mem);
    Ok(out)
}

/// captri's rule: a pixel whose centre is at least 0.5 px inside a triangle must have the colour, one at least
/// 0.5 px outside all of them the clear word; the rest (edges) is not checked.
pub fn classify(d: &Desc, px: f32, py: f32) -> Option<bool> {
    let dr = &d.draws[0];
    let n = dr.vertices / 3;
    let mut edge = false;
    for t in 0..n {
        let v: Vec<(f32, f32)> = dr.corners.iter().map(|[x, y]| {
            let y = ((y + 1.0) * 0.5 + t as f32) / n as f32 * 2.0 - 1.0;
            ((x + 1.0) * 0.5 * d.width() as f32, (y + 1.0) * 0.5 * d.height() as f32)
        }).collect();
        let area = (v[1].0 - v[0].0) * (v[2].1 - v[0].1) - (v[1].1 - v[0].1) * (v[2].0 - v[0].0);
        let s = if area > 0.0 { 1.0 } else { -1.0 };
        let mut dmin = f32::MAX;
        for k in 0..3 {
            let (a, b) = (v[k], v[(k + 1) % 3]);
            let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
            let dist = s * ((b.0 - a.0) * (py - a.1) - (b.1 - a.1) * (px - a.0)) / len;
            dmin = dmin.min(dist);
        }
        if dmin >= 0.5 {
            return Some(true);
        }
        if dmin > -0.5 {
            edge = true;
        }
    }
    if edge { None } else { Some(false) }
}

/// Checks every pixel by captri's rule; `px(x, y)` reads one pixel word. Expected words are those the target holds
/// (R and B swapped for BGRA8). Prints the rows up to 64 wide ('#' colour, '.' clear, '-' untouched, '?' other).
fn check(d: &Desc, what: &str, px: impl Fn(usize, usize) -> Option<u32>) -> Check {
    let (w, h) = (d.width() as usize, d.height() as usize);
    let (colour, clear) = (d.target.pixel(d.draws[0].colour), d.target.pixel(d.clear));
    let mut c = Check::default();
    for y in 0..h {
        let mut row = String::new();
        for x in 0..w {
            let v = px(x, y).unwrap_or(0);
            row.push(if v == colour { '#' } else if v == clear { '.' } else if v == 0xdead_beef { '-' } else { '?' });
            match classify(d, x as f32 + 0.5, y as f32 + 0.5) {
                None => c.edge += 1,
                Some(inside) if v == if inside { colour } else { clear } => c.ok += 1,
                Some(_) => c.bad += 1,
            }
        }
        if w <= 64 {
            println!("{what} {y:3} {row}");
        }
    }
    c
}

fn usage() -> ! {
    eprintln!("usage: draw [--dry] [--dir DIR] [--size N | --width W --height H] [--linear] [--bgra8] [--keeplayout] [--force] \
        [--tris N(1..64)] [--colour ABGR_HEX] [--shift PIXELS(-8..8)]");
    std::process::exit(2);
}

#[allow(dead_code)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut dry, mut dir, mut o) = (false, String::from("."), Opts::default());
    let mut i = 0;
    while i < args.len() {
        let v = args.get(i + 1);
        let ok = match args[i].as_str() {
            "--dry" => { dry = true; i += 1; true }
            "--force" => { o.force = true; i += 1; true }
            "--linear" => { o.linear = true; i += 1; true }
            "--bgra8" => { o.bgra8 = true; i += 1; true }
            "--keeplayout" => { o.keep_layout = true; i += 1; true }
            flag => {
                i += 2;
                match (flag, v) {
                    ("--dir", Some(v)) => { dir = v.clone(); true }
                    ("--size", Some(v)) => v.parse().map(|n| (o.width, o.height) = (n, n)).is_ok(),
                    ("--width", Some(v)) => v.parse().map(|n| o.width = n).is_ok(),
                    ("--height", Some(v)) => v.parse().map(|n| o.height = n).is_ok(),
                    ("--tris", Some(v)) => v.parse().map(|n| o.tris = n).is_ok(),
                    ("--colour", Some(v)) => u32::from_str_radix(v, 16).map(|n| o.colour = n).is_ok(),
                    ("--shift", Some(v)) => v.parse().map(|n| o.shift = n).is_ok(),
                    _ => false,
                }
            }
        };
        if !ok {
            usage();
        }
    }
    if !(1..=64).contains(&o.tris) || !(-8..=8).contains(&o.shift) {
        usage();
    }
    let t: Box<dyn Transport> = if dry {
        Box::new(smelt_kmd::Recorder::new(true))
    } else {
        #[cfg(unix)]
        match smelt_kmd::transport::Ioctl::open() {
            Ok(t) => Box::new(t),
            Err(e) => {
                eprintln!("STOP: open renderD128 errno {e}");
                std::process::exit(1);
            }
        }
        #[cfg(not(unix))]
        {
            eprintln!("only --dry works here");
            std::process::exit(2);
        }
    };
    match run(t, Path::new(&dir), &o) {
        Ok(r) if dry => println!("DONE (dry: packets only, picture not checked; {} pixels checked)", r.copy.ok + r.copy.bad),
        Ok(r) if r.pass() => println!("DONE"),
        Ok(_) => {
            println!("DONE, WRONG PICTURE");
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("STOP: {e}");
            println!("FAILED");
            std::process::exit(1);
        }
    }
}
