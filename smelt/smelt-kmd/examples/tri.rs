// tri: the render of pvr/rawtri.c (clear + one triangle, 32x32) through smelt-kmd, then a 137.4 copy to a linear
// buffer and a check of every pixel.
//
//   tri [--dry] [--dir DIR] [COLOUR_ABGR_HEX SHIFT_PIXELS]
//
// Reads DIR/tri.cmd and DIR/tri_va.bin (default DIR: .) at run time: vendor data from tools/mktri.py, never in the
// repository. --dry: no driver; prints the packets (PKT lines, as `rawtri --dry`) and checks no picture.
// Run on the phone only with iOS shut down. Kernel driver 26.1.6967606 only.

use smelt_kmd::{Buffer, BufferSet, Device, Error, FreeList, HwrtSet, MemContext, Place, RenderContext, RenderContextDesc,
    RenderKick, Result, SyncBlock, Timeline, TransferContext, Transport, Update};
use std::path::Path;

const VA_IMAGE: u64 = 0x80_0036_f000; // colour target, 32x32 RGBA8, compressed layout (header at 0xec00000000)
const VA_READBACK: u64 = 0x80_0037_3000; // target of the 137.4 copy (linear)
const VA_SPILL: u64 = 0x80_0012_3000;
const VA_CONST: u64 = 0x80_0037_5000; // shader constants: 3 x,y float pairs, triangle count, pad, RGBA floats at +0x20
const SIZE: u32 = 32;
const CLEAR_WORD: u32 = 0xff40_0000;
const Z: u64 = 0x8000_0000; // ZERO_ON_ALLOC
const SUB: &str = "PMR sub-allocated";
const WAIT_MS: i32 = 2000;

/// Buffers the CPU cannot read (not in tri_va.bin), as rawtri allocates them: GPU address, size, flags, name.
const HIDDEN: [(u64, u64, u64, &str); 19] = [
    (0x80_0002_3000, 0x1000, Z | 0x303, SUB), (0x80_0002_4000, 0x19000, Z | 0x303, SUB), (0x80_0003_d000, 0x19000, Z | 0x303, SUB),
    (0x80_0005_6000, 0x1000, Z | 0x3, SUB), (0x80_0005_7000, 0x19000, Z | 0x303, SUB), (0x80_0007_0000, 0x19000, Z | 0x303, SUB),
    (0x80_0008_9000, 0x19000, Z | 0x303, SUB), (0x80_000a_2000, 0x19000, Z | 0x303, SUB), (0x80_000b_b000, 0x1000, Z | 0x3, SUB),
    (0xeb_0000_0000, 0x1000, Z | 0x303, SUB), // geometry context data points here
    (0x80_000b_c000, 0x19000, Z | 0x303, SUB), (0x80_000d_5000, 0x19000, Z | 0x303, SUB), (0x80_000e_e000, 0x19000, Z | 0x303, SUB),
    (0x80_0010_7000, 0x19000, Z | 0x303, SUB), // TA +0x48/+0x50 and 3D +0x98.. point here
    (0x80_0012_2000, 0x1000, 0x0500_0000_0000_0103, SUB), // TA +0x10, 3D +0x88; exact vendor flags
    (VA_IMAGE, 0x2000, Z | 0x333, "rawtri colour"),
    (0x80_0037_2000, 0x1000, Z | 0x333, "rawtri vertex"),
    (VA_READBACK, 0x2000, Z | 0x33, "rawtri readback"),
    (0xf0_0001_0000, 0x1000, Z | 0x333, "rawtri image_state"),
];
const PM_FLAGS: u64 = 0x40_0400_4103;
const PM: &str = "PMFreeListAndStateBuffer";
const PM_FL: [u64; 3] = [0xfa_4004_1000, 0xfa_4004_2000, 0xfa_4004_3000];
const PM_ML: [u64; 3] = [0xfa_0000_0000, 0xfa_0000_4000, 0xfa_0000_7000];
const PM_ST: [u64; 3] = [0xfa_0000_3000, 0xfa_0000_6000, 0xfa_0000_9000];
const TAIL_PTR: [u64; 3] = [0x80_0002_0400, 0x80_0002_0b00, 0x80_0002_0e00]; // CAPTURE: 130.11 tail pointer arrays

/// tri.cmd: the five vendor command blobs, in words.
pub struct Cmd {
    frag: Vec<u32>,
    geom: Vec<u32>,
    ta: Vec<u32>,
    d3: Vec<u32>,
    tdm: Vec<u32>,
}

fn bytes(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|x| x.to_le_bytes()).collect()
}
fn input(e: impl std::fmt::Display) -> Error {
    Error::Input(e.to_string())
}

pub fn load_cmd(dir: &Path) -> Result<Cmd> {
    let b = std::fs::read(dir.join("tri.cmd")).map_err(|e| input(format!("tri.cmd: {e}")))?;
    let sizes = [0x78, 0xf8, 176, 584, 56];
    if b.len() != sizes.iter().sum::<usize>() {
        return Err(input(format!("tri.cmd size {}", b.len())));
    }
    let w: Vec<u32> = b.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect();
    let mut parts = Vec::new();
    let mut at = 0;
    for s in sizes {
        parts.push(w[at..at + s / 4].to_vec());
        at += s / 4;
    }
    let tdm = parts.pop().unwrap_or_default();
    let d3 = parts.pop().unwrap_or_default();
    let ta = parts.pop().unwrap_or_default();
    let geom = parts.pop().unwrap_or_default();
    let frag = parts.pop().unwrap_or_default();
    if ta[4] != 0x0012_2100 || ta[6] != 0x0002_0d80 || ta[33] != 0x001f_001f || d3[26] != 0x001f_001f {
        return Err(input("tri.cmd is not the 32x32 baseline"));
    }
    Ok(Cmd { frag, geom, ta, d3, tdm })
}

/// What the run saw.
#[derive(Debug, Default)]
pub struct Outcome {
    pub image_words_changed: u32,
    pub ok: u32,
    pub bad: u32,
    pub written_outside: u32,
}

/// The whole run: connect, buffers, contexts, render, copy, check, clean-up in rawtri's order.
pub fn run(t: Box<dyn Transport>, dir: &Path, colour: u32, shift: i32) -> Result<Outcome> {
    let mut cmd = load_cmd(dir)?;
    let va_bin = std::fs::read(dir.join("tri_va.bin")).map_err(|e| input(format!("tri_va.bin: {e}")))?;
    let dev = Device::connect(t)?;
    let r = job(&dev, &mut cmd, &va_bin, colour, shift);
    let c = dev.close();
    let out = r?;
    c.map(|_| out)
}

fn job(dev: &Device, cmd: &mut Cmd, va_bin: &[u8], colour: u32, shift: i32) -> Result<Outcome> {
    let mem = MemContext::new(dev)?;
    for i in 0..16u32 {
        let h = mem.open_heap(i)?;
        if h.base != smelt_kmd::abi::HEAP_BASES[i as usize] {
            return Err(Error::HeapLayout { index: i, base: h.base });
        }
    }
    // Hidden buffers, the sparse spill buffer, then the prepared buffers of tri_va.bin; freed in reverse.
    let bufs = BufferSet::new();
    let mut hidden: Vec<&Buffer> = Vec::new();
    for &(va, size, flags, name) in &HIDDEN {
        hidden.push(bufs.add(mem.alloc(Place::At(va), size, flags, name)?));
    }
    let (image, readback) = (hidden[15], hidden[17]);
    let pages: Vec<u32> = (1..=0x17f).collect(); // the vendor adds pages 1..0x17f right away
    bufs.add(mem.alloc_sparse(Place::At(VA_SPILL), 0x24_0000, 0x40303, "Spill buffer", 0x240, &pages)?);
    let mut prep: Vec<&Buffer> = Vec::new();
    let mut at = 0;
    while at + 24 <= va_bin.len() {
        let h = |k: usize| u64::from_le_bytes(va_bin[at + 8 * k..at + 8 * k + 8].try_into().unwrap_or([0; 8]));
        let (va, size, flags) = (h(0), h(1), h(2));
        at += 24;
        if prep.len() == 40 || size & 0xfff != 0 || size > 0x10_0000 || flags & 0x30 != 0x30 || at + size as usize > va_bin.len() {
            return Err(input(format!("tri_va.bin record {}", prep.len())));
        }
        let b = bufs.add(mem.alloc(Place::At(va), size, flags, SUB)?);
        let data = &va_bin[at..at + size as usize];
        at += size as usize;
        let last = u32::from_le_bytes(data[data.len() - 4..].try_into().unwrap_or([0; 4]));
        if !b.write_bytes(0, data) || b.read(size as usize / 4 - 1) != Some(last) {
            return Err(input(format!("readback of prepared buffer {}", prep.len())));
        }
        prep.push(b);
    }
    if prep.len() != 31 {
        return Err(input(format!("tri_va.bin must hold 31 buffers, has {}", prep.len())));
    }
    mem.invalidate_fbsc_table(1)?; // the vendor does this before it maps the compressed image
    println!("ok {} hidden + 1 sparse + {} prepared buffers", HIDDEN.len(), prep.len());

    // Render context, free lists, sync prims, three HWRT data sets (the render uses the third).
    let (frag, geom) = (bytes(&cmd.frag), bytes(&cmd.geom));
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

    let mut out = Outcome::default();
    let k = prep.iter().find(|b| b.va() == VA_CONST).copied().ok_or(input("no constants buffer"))?;
    set_constants(k, colour, shift)?;
    {
        let (tla, tl3) = (Timeline::new(dev, "rawtri-TA")?, Timeline::new(dev, "rawtri-3D")?);
        // TA +0xa0: firmware address of this set's sync prim, the only run-dependent word of both commands.
        cmd.ta[0xa0 / 4] = sync.fw_addr() + 0x10;
        let (ta, d3) = (bytes(&cmd.ta), bytes(&cmd.d3));
        let (fta, f3d) = rctx.kick(&RenderKick { spill: None,
            hwrt: &sets[2], sync: &sync, update_ta: Update { offset: 0x10, value: 1 }, update_3d: Update { offset: 0x10, value: 2 },
            update_pr: Update { offset: 0x10, value: 1 }, cmd_ta: &ta, cmd_3d: &d3, ta_timeline: &tla, timeline_3d: &tl3, job_ref: 1,
        })?;
        fta.wait(WAIT_MS)?;
        f3d.wait(WAIT_MS)?;
        out.image_words_changed = (0..0x800).filter(|&i| image.read(i).unwrap_or(0) != 0).count() as u32;
        println!("RENDER colour target words changed: {} of 2048 (0 = the render wrote nothing)", out.image_words_changed);
    }
    {
        let tl = Timeline::new(dev, "rawtri-TDM")?;
        let tctx = TransferContext::new(&mem, 1, 4, 0xffff_ffff, 0x10)?;
        for i in 0..0x800 {
            readback.write(i, 0xdead_beef);
        }
        let f = tctx.submit(&bytes(&cmd.tdm), &tl, 4, 0x4000_0000, "TDM")?;
        f.wait(WAIT_MS)?;
        check(readback, colour, shift, &mut out);
    }
    // Clean-up in rawtri's order (drops would do it anyway, children first).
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

fn set_constants(k: &Buffer, colour: u32, shift: i32) -> Result<()> {
    let base = [-0.5f32, 0.5, 0.5, 0.5, 0.0, -0.5];
    for (i, v) in base.iter().enumerate() {
        if k.read(i) != Some(v.to_bits()) {
            return Err(input(format!("constants differ from captri pos=0, word {i}")));
        }
    }
    if k.read(6) != Some(1) || k.read(8) != Some(0x3f80_0000) {
        return Err(input("constants differ from the baseline"));
    }
    for i in 0..3 {
        k.write(2 * i, (base[2 * i] + shift as f32 * 2.0 / SIZE as f32).to_bits());
    }
    for i in 0..4 {
        k.write(8 + i, ((colour >> (8 * i) & 0xff) as f32 / 255.0).to_bits());
    }
    std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

fn covered(x: i32, y: i32) -> bool {
    let half = if (9..=23).contains(&y) { (y - 9) / 2 + 1 } else { 0 };
    x + half >= 16 && x < 16 + half
}

fn check(px: &Buffer, colour: u32, shift: i32, out: &mut Outcome) {
    for y in 0..SIZE as i32 {
        let mut row = String::new();
        for x in 0..SIZE as i32 {
            let w = px.read((y * SIZE as i32 + x) as usize).unwrap_or(0);
            let want = if covered(x - shift, y) { colour } else { CLEAR_WORD };
            row.push(if w == colour { '#' } else if w == CLEAR_WORD { '.' } else if w == 0xdead_beef { '-' } else { '?' });
            if w == want { out.ok += 1 } else { out.bad += 1 }
        }
        println!("ROW {y:3} {row}");
    }
    out.written_outside = ((SIZE * SIZE) as usize..0x800).filter(|&i| px.read(i) != Some(0xdead_beef)).count() as u32;
    println!("RESULT {} ok={} bad={} written_outside={}", if out.bad == 0 && out.written_outside == 0 { "PASS" } else { "FAIL" },
        out.ok, out.bad, out.written_outside);
}

#[allow(dead_code)]
fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let dry = args.first().is_some_and(|a| a == "--dry");
    if dry {
        args.remove(0);
    }
    let mut dir = String::from(".");
    if args.first().is_some_and(|a| a == "--dir") && args.len() >= 2 {
        dir = args.remove(1);
        args.remove(0);
    }
    let (mut colour, mut shift) = (0xff00_00ffu32, 0i32);
    if args.len() == 2 {
        colour = u32::from_str_radix(&args[0], 16).unwrap_or(u32::MAX);
        shift = args[1].parse().unwrap_or(99);
    }
    if !(args.is_empty() || args.len() == 2) || colour == u32::MAX || !(-8..=8).contains(&shift) {
        eprintln!("usage: tri [--dry] [--dir DIR] [COLOUR_ABGR_HEX SHIFT_PIXELS(-8..8)]");
        std::process::exit(2);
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
    match run(t, Path::new(&dir), colour, shift) {
        Ok(o) if dry => println!("DONE (dry: packets only, picture not checked; {} words checked)", o.ok + o.bad),
        Ok(o) if o.bad == 0 && o.written_outside == 0 => println!("DONE"),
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
