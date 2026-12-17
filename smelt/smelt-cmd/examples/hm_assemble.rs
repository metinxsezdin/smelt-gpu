//! hm_assemble ALLOC PAGE0 HM_JSON EXPECT_JSON [REF] [OUT]: the HM1 job from our own parts through assemble.rs (no
//! capture base). ALLOC: allocator buffer list (va bytes flags); PAGE0: driver page-0 buffers (external, local, never
//! in git); HM_JSON: compiler own_pair_hm output; EXPECT_JSON: our data (pvr/sh/expect_hm2.py). With REF (a rawtri
//! input dir, e.g. p6) prints every differing word per buffer; with OUT writes the input.
use smelt_cmd::assemble::{self, Alloc, Page0};
use smelt_cmd::pairjob::{pair_job, PairJob};
use smelt_cmd::snap::Snapshot;
use std::path::Path;

fn main() -> Result<(), String> {
    let a: Vec<String> = std::env::args().collect();
    let alloc = Alloc::load(Path::new(&a[1]))?;
    let page0 = Page0::load(Path::new(&a[2]))?;
    let hm = std::fs::read_to_string(&a[3]).map_err(|e| e.to_string())?;
    let ex = std::fs::read_to_string(&a[4]).map_err(|e| e.to_string())?;
    let sync = std::env::var("SYNC")
        .ok()
        .and_then(|s| u32::from_str_radix(s.trim_start_matches("0x"), 16).ok())
        .ok_or("SYNC (firmware sync address, a run-time input) needed")?;
    let s = pair_job(&PairJob::from_json(&hm, &ex, sync)?, &alloc, &page0)?;
    if let Some(r) = a.get(5) {
        let r = Snapshot::load_tri(Path::new(r))?;
        let dd = assemble::diff(&s, &r);
        for (k, n, first) in assemble::by_buffer(&r, &dd) {
            println!("DIFF {k}: {n} words (first {first})");
        }
        println!("TOTAL {} words differ", dd.len());
    }
    if let Some(out) = a.get(6) {
        assemble::write_tri(&s, Path::new(out))?;
    }
    Ok(())
}
