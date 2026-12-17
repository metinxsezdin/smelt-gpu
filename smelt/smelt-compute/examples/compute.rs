// compute: run 7 of pvr/PDS-NOTES.md section 8/9 (rawcompute --submit-own ot_c5_b2end.own 0x100 chain5_same.txt)
// with the tables built by smelt-compute and submitted through smelt-kmd.
//
//   compute [--dry] [--va VA_BIN] [--write-own FILE] [CODE EXPECT]
//
// CODE: USC code file (default chain5.bin), EXPECT: 1024 hex words (default chain5_same.txt), VA_BIN default va.bin
// (pvrcompute/va_compute.bin). From va.bin only record 8 is used (0xda00010000, the context-switch programs the
// context data points at): vendor data read at run time, never in the repository. Everything else (stream, PDS
// programs and data, descriptor, constants, code, block-2 program, FW command, context data) is built here.
// --dry: no driver; prints the packets (PKT lines) and checks nothing on the GPU. --write-own FILE: also writes the
// built records in va.bin format (for `rawcompute --submit-own FILE 0x100 EXPECT`).
// Run on the phone only with iOS shut down. Kernel driver 26.1.6967606 only.

use smelt_compute::{Buf, Job, Spec, CONTEXT_BUF, CONTEXT_BUF_INDEX, CONTEXT_BUF_SIZE, FW_BUF1, FW_BUF2, VENDOR_CONSTS, VENDOR_CONTEXT};
use smelt_kmd::{Buffer, BufferSet, ComputeContext, Device, Error, MemContext, Place, Result, Timeline, Transport};

/// rawcompute's buffers (GPU address, size, flags, PMR annotation). The annotations are rawcompute's so that the
/// packets (annotation length) equal those of run 7. The 0x20000 stream slot is not used with our own stream; it
/// is kept so the job is the one that ran.
const DST: u64 = 0x80_0036_f000;
const BASE: [(u64, u64, u64, &str); 4] = [
    (FW_BUF1, 0x1000, 0x8000_0033, "rawcompute fw1"),
    (FW_BUF2, 0x1000, 0x8000_0033, "rawcompute fw2"),
    (0x80_0037_1000, 0x20000, 0x333, "rawcompute stream"),
    (DST, 0x2000, 0x8000_0033, "rawcompute dst"),
];
const WORDS: usize = 1024;
const WAIT_MS: i32 = 2000;

fn input(e: impl std::fmt::Display) -> Error {
    Error::Input(e.to_string())
}

/// Inputs, all read and checked before the first bridge call.
pub struct Inputs {
    pub job: Job,
    pub ctx_buf: Vec<u8>,
    pub expect: Vec<u32>,
}

pub fn load(va_bin: &[u8], code: &[u8], expect_text: &str) -> Result<Inputs> {
    let recs = smelt_compute::read_records(va_bin).map_err(input)?;
    let r = recs.get(CONTEXT_BUF_INDEX).ok_or(input("va.bin has no record 8"))?;
    if r.va != CONTEXT_BUF || r.data.len() as u64 != CONTEXT_BUF_SIZE || r.flags != 0x333 {
        return Err(input(format!("va.bin record 8 is {:#x} size {:#x} flags {:#x}, not the sub_3_4 capture", r.va, r.data.len(), r.flags)));
    }
    if !VENDOR_CONTEXT.inside(r.va, r.data.len() as u64) {
        return Err(input("context data points outside va.bin record 8"));
    }
    let expect = smelt_compute::parse_words(expect_text, WORDS).map_err(input)?;
    let bufs = [Buf { va: DST, size: 0x1000 }];
    let job = smelt_compute::build(&Spec::new(code, 1, &bufs, &VENDOR_CONSTS)).map_err(input)?;
    Ok(Inputs { job, ctx_buf: r.data.clone(), expect })
}

/// What the run saw. `mem`: every CPU-mapped buffer just before the kick (for the packet test).
#[derive(Debug, Default)]
pub struct Outcome {
    pub good: u32,
    pub first_wrong: Option<usize>,
    pub written_outside: u32,
    pub mem: Vec<(u64, Vec<u8>)>,
    pub ctx_data: Vec<u8>,
    pub fw_cmd: Vec<u8>,
}

pub fn run(t: Box<dyn Transport>, inp: &Inputs, snapshot: bool) -> Result<Outcome> {
    let dev = Device::connect(t)?;
    let r = job(&dev, inp, snapshot);
    let c = dev.close();
    let out = r?;
    c.map(|_| out)
}

fn fill(b: &Buffer, data: &[u8], what: &str) -> Result<()> {
    let last = data.len() / 4 - 1;
    let want = u32::from_le_bytes([data[4 * last], data[4 * last + 1], data[4 * last + 2], data[4 * last + 3]]);
    if !b.write_bytes(0, data) || b.read(last) != Some(want) {
        return Err(input(format!("readback of {what} at {:#x}", b.va())));
    }
    Ok(())
}

fn job(dev: &Device, inp: &Inputs, snapshot: bool) -> Result<Outcome> {
    let mem = MemContext::new(dev)?;
    let check_heap = |i: u32| -> Result<()> {
        let h = mem.open_heap(i)?;
        if h.base != smelt_kmd::abi::HEAP_BASES[i as usize] {
            return Err(Error::HeapLayout { index: i, base: h.base });
        }
        Ok(())
    };
    // rawcompute's order: heap 1, its 4 buffers, the other heaps, va.bin #8, our records.
    check_heap(1)?;
    let base = BufferSet::new();
    let mut b: Vec<&Buffer> = Vec::new();
    for &(va, size, flags, name) in &BASE {
        b.push(base.add(mem.alloc(Place::At(va), size, flags, name)?));
    }
    let (stream_slot, dst) = (b[2], b[3]);
    stream_slot.write(0, 0x1234_5678);
    if stream_slot.read(0) != Some(0x1234_5678) {
        return Err(input("CPU write/readback"));
    }
    stream_slot.write(0, 0);
    if (0..0x800).any(|i| dst.read(i) != Some(0)) {
        return Err(input("destination not zero"));
    }
    for i in (0..16).filter(|&i| i != 1) {
        check_heap(i)?;
    }
    let extra = BufferSet::new();
    fill(extra.add(mem.alloc(Place::At(CONTEXT_BUF), CONTEXT_BUF_SIZE, 0x333, "rawcompute extra")?), &inp.ctx_buf, "va.bin #8")?;
    for r in &inp.job.records {
        fill(extra.add(mem.alloc(Place::At(r.va), r.data.len() as u64, r.flags & 0xffff_ffff, "rawcompute own")?), &r.data, "own record")?;
    }
    println!("ok 4 buffers + va.bin #8 + {} own records, stream {:#x}", inp.job.records.len(), inp.job.stream);

    let mut out = Outcome { ctx_data: smelt_compute::words_to_bytes(&VENDOR_CONTEXT.words()), fw_cmd: inp.job.fw_cmd_bytes(), ..Default::default() };
    let tl = Timeline::new(dev, "TV-rawcompute")?;
    // rawcompute: priority 1, flags 0, deadline 0xffffffff, CCB 0 (default).
    let cctx = ComputeContext::new(&mem, 1, &out.ctx_data, 0, 0xffff_ffff, 0)?;
    for i in 0..WORDS {
        dst.write(i, smelt_compute::seed(i as u32));
    }
    if snapshot {
        for buf in base.iter().chain(extra.iter()) {
            let bytes = (0..buf.size() as usize / 4).flat_map(|i| buf.read(i).unwrap_or(0).to_le_bytes()).collect();
            out.mem.push((buf.va(), bytes));
        }
    }
    {
        let f = cctx.kick(&out.fw_cmd, &tl, 1, "Compute dispatch")?;
        f.wait(WAIT_MS)?; // not signalled: the device is poisoned, nothing is freed (smelt-kmd rule)
    }
    for (i, &want) in inp.expect.iter().enumerate() {
        if dst.read(i) == Some(want) {
            out.good += 1;
        } else if out.first_wrong.is_none() {
            out.first_wrong = Some(i);
        }
    }
    out.written_outside = (WORDS..0x800).filter(|&i| dst.read(i) != Some(0)).count() as u32;
    if let Some(i) = out.first_wrong {
        println!("FIRST WRONG v[{i}] = {:08x} expected {:08x}", dst.read(i).unwrap_or(0), inp.expect[i]);
    }
    println!("RESULT words={} expected=1024 written_outside={}", out.good, out.written_outside);
    // Clean-up: compute context, timeline, our records and #8 (reverse), the 4 buffers (reverse), heaps, context.
    drop(cctx);
    drop(tl);
    drop(extra);
    drop(base);
    drop(mem);
    Ok(out)
}

#[allow(dead_code)]
fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut flag = |name: &str, with_value: bool| -> Option<String> {
        let i = args.iter().position(|a| a == name)?;
        args.remove(i);
        if with_value {
            (i < args.len()).then(|| args.remove(i))
        } else {
            Some(String::new())
        }
    };
    let dry = flag("--dry", false).is_some();
    let va = flag("--va", true).unwrap_or_else(|| "va.bin".into());
    let write_own = flag("--write-own", true);
    if !(args.is_empty() || args.len() == 2) || args.iter().any(|a| a.starts_with("--")) {
        eprintln!("usage: compute [--dry] [--va VA_BIN] [--write-own FILE] [CODE EXPECT]");
        std::process::exit(2);
    }
    let (code, expect) = if args.len() == 2 { (args[0].clone(), args[1].clone()) } else { ("chain5.bin".into(), "chain5_same.txt".into()) };
    let read = |p: &str| std::fs::read(p).map_err(|e| input(format!("{p}: {e}")));
    let inp = read(&va).and_then(|v| {
        let c = read(&code)?;
        let e = read(&expect)?;
        load(&v, &c, &String::from_utf8_lossy(&e))
    });
    let inp = match inp {
        Ok(i) => i,
        Err(e) => {
            eprintln!("STOP: {e}");
            println!("FAILED");
            std::process::exit(1);
        }
    };
    if let Some(p) = write_own {
        if let Err(e) = std::fs::write(&p, inp.job.to_va_bin()) {
            eprintln!("STOP: {p}: {e}");
            std::process::exit(1);
        }
        println!("wrote {p}");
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
    match run(t, &inp, false) {
        Ok(_) if dry => println!("DONE (dry: packets only, nothing ran)"),
        Ok(o) if o.good == WORDS as u32 && o.written_outside == 0 => println!("DONE"),
        Ok(_) => {
            println!("DONE, WRONG WORDS");
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("STOP: {e}");
            println!("FAILED");
            std::process::exit(1);
        }
    }
}
