//! hm_full BASE: smelt-cmd's single-target build (build.rs, Desc linear 32x32 RGBA8) against the HM1 capture, block by
//! block: commands (TA, 3D, contexts; TDM not sent by rawtex) and every memory block at its address. Prints per block
//! identical / differing words, the differing offsets, so the words still taken from the capture can be listed.
use smelt_cmd::snap::{Snapshot, PARTS};
use smelt_cmd::{Desc, Format, Target, Tiling};
use std::path::Path;

fn main() -> Result<(), String> {
    let a: Vec<String> = std::env::args().collect();
    let base = Snapshot::load_tri(Path::new(&a[1]))?;
    let mut d = Desc::new(Target {
        width: 32,
        height: 32,
        tiling: Tiling::Linear,
        format: Format::Rgba8,
    });
    let ta = &base.parts["TA"];
    d.layout.consts = 0x80_0037_6000;
    d.layout.state_record = ta[0x18 / 4] as u64 | ((ta[0x1c / 4] & 0xff) as u64) << 32;
    let sync = ta[0xa0 / 4];
    let b = smelt_cmd::build(&d, &smelt_cmd::fixed::geom_ctx_input(), sync)
        .map_err(|e| e.to_string())?;
    for ((name, _), blk) in PARTS.iter().zip(b.commands()) {
        let v = &base.parts[name];
        let diff: Vec<String> = blk
            .words
            .iter()
            .zip(v)
            .enumerate()
            .filter(|(_, (x, y))| x != y)
            .map(|(i, (x, y))| format!("+{:#x} {y:08x}->{x:08x}", 4 * i))
            .collect();
        println!(
            "CMD {name}: {}/{} identical {}",
            blk.words.len() - diff.len(),
            blk.words.len(),
            diff.join(" ")
        );
    }
    for p in &b.mem {
        let v = base
            .find(p.va, p.block.words.len())
            .map(|(i, at)| base.bufs[i].words[at..at + p.block.words.len()].to_vec());
        match v {
            None => println!("MEM {} @{:#x}: not in the base", p.block.name, p.va),
            Some(v) => {
                let diff: Vec<String> = p
                    .block
                    .words
                    .iter()
                    .zip(&v)
                    .enumerate()
                    .filter(|(_, (x, y))| x != y)
                    .map(|(i, (x, y))| format!("+{:#x} {y:08x}->{x:08x}", 4 * i))
                    .collect();
                println!(
                    "MEM {} @{:#x}: {}/{} identical {}",
                    p.block.name,
                    p.va,
                    p.block.words.len() - diff.len(),
                    p.block.words.len(),
                    diff.iter().take(12).cloned().collect::<Vec<_>>().join(" ")
                );
            }
        }
    }
    // fixed programs (fixed::all_blocks: per-render, background, end-of-tile PDS and USC code, PDS page 0 blocks)
    for p in smelt_cmd::fixed::all_blocks(&d.layout) {
        let v = base
            .find(p.va, p.block.words.len())
            .map(|(i, at)| base.bufs[i].words[at..at + p.block.words.len()].to_vec());
        let n = v
            .as_ref()
            .map(|v| p.block.words.iter().zip(v).filter(|(x, y)| x == y).count());
        println!(
            "FIXED {} @{:#x}: {:?}/{} identical",
            p.block.name,
            p.va,
            n,
            p.block.words.len()
        );
    }
    // end-of-tile program (passes.rs eot_program_t, linear RGBA8, one stored cleared target): find it in the USC heap
    use smelt_cmd::passes::{eot_program_t, AttFormat, Attachment, LoadOp};
    let att = [Attachment {
        format: AttFormat::Rgba8,
        load: LoadOp::Clear,
        store: true,
        memoryless: false,
        clear: [d.clear, 0],
    }];
    let e = eot_program_t(&att, None, true).map_err(|e| e.to_string())?;
    let w = &e.words;
    let mut found = None;
    for b in &base.bufs {
        if b.va >> 32 != 0xe0 || b.words.len() < w.len() {
            continue;
        }
        for i in 0..=b.words.len() - w.len() {
            if b.words[i..i + w.len()] == w[..] {
                found = Some(b.va + 4 * i as u64);
            }
        }
    }
    println!(
        "EOT USC program ({} words, passes.rs): {:x?}",
        w.len(),
        found.map(|a| format!("identical at {a:#x}"))
    );
    // draw 0's full state: build.rs puts it at consts + 0x110 (rawtri's literal block before it); HM1 at consts + 0x100
    let c = b
        .mem
        .iter()
        .find(|m| m.va == d.layout.consts)
        .ok_or("constants")?;
    let st = &c.block.words[0x110 / 4..0x110 / 4 + 23];
    let v = base
        .find(0x80_0037_6100, 23)
        .map(|(i, at)| base.bufs[i].words[at..at + 23].to_vec())
        .unwrap();
    for k in 0..23 {
        if st[k] != v[k] {
            println!(
                "STATE word {k} (+{:#x}): vendor {:08x} build.rs {:08x}",
                4 * k,
                v[k],
                st[k]
            );
        }
    }
    Ok(())
}
