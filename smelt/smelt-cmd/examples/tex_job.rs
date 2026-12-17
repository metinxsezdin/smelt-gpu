//! tex_job BASE PAGE0 OUT [--usc FILE] [--lits hex,..]: a textured one-draw input from parameters through
//! texjob::tex_job (assemble.rs, no capture base patched). BASE (a mkk03 base of a tap/blur capture, scratchpad only)
//! gives the allocator's buffer list, the captri pipeline operands and, for the check, our parameters' values
//! (literals, uniform words and offsets, descriptor register, the fragment USC words) unless given. PAGE0: the
//! external page-0 / NEEDED-code file. Prints every differing word per buffer (assemble::diff); OUT gets the input.
use smelt_cmd::assemble::{self, Alloc, Page0};
use smelt_cmd::draws::{decode_pds_data, operands_from, FragJob, PDS, USC};
use smelt_cmd::snap::Snapshot;
use smelt_cmd::texjob::{tex_job, TexJob};
use std::path::Path;

fn main() -> Result<(), String> {
    let a: Vec<String> = std::env::args().collect();
    let base = Snapshot::load_tri(Path::new(&a[1]))?;
    let page0 = Page0::load(&Path::new(&a[2]).join("tri_va.bin")).or_else(|_| Page0::load(Path::new(&a[2])))?;
    let tex_va = 0x80_0037_0000u64;
    // flags 0x333 for the PDS data page and 0xf040011000 (the passing rawtex inputs' flags; pageclass.py)
    let fl = |va: u64, f: u64| if [0xda_0001_f000, 0xf0_4001_1000].contains(&va) && f == 0x331 { 0x333 } else { f };
    let mut alloc = Alloc { bufs: base.bufs.iter().map(|b| (b.va, 4 * b.words.len() as u64, fl(b.va, b.flags))).collect() };
    if !alloc.bufs.iter().any(|b| b.0 == tex_va) {
        alloc.bufs.push((tex_va, 0x1000, 0x333));
    }
    let rd = |x: u64, n: usize| base.find(x, n).map(|(i, at)| base.bufs[i].words[at..at + n].to_vec());
    let pl = operands_from(&rd, 0xeb_0000_2000)?;
    let st = rd(pl.programs.consts + 0x100, 1).map(|_| ()).ok_or("consts")?;
    let _ = st;
    // our parameters (values from BASE for the check)
    let s = rd(0xeb_0000_2000, 40).ok_or("stream")?;
    let full = rd(0x80_0000_0000 + ((s[18] as u64) << 2), 23).ok_or("state")?;
    let (fl, fu) = decode_pds_data(&rd(PDS + full[4] as u64, 16).ok_or("frag block")?).ok_or("frag decode")?;
    let consts = pl.programs.consts;
    let lit = fl.iter().find(|x| x.2 >= consts + 0x100 && x.2 < consts + 0x200).copied();
    let ub = fl.iter().find(|x| x.2 >> 16 != consts >> 16 && x.2 != 0x80_0002_0c00).ok_or("uniform DMA")?;
    let desc_ao = fl.iter().find(|x| x.2 == 0x80_0002_0c00).ok_or("descriptor DMA")?.0;
    let (sl, _) = decode_pds_data(&rd(PDS + s[4] as u64, ((s[3] >> 1) & 0xff) as usize * 4).ok_or("shared")?).ok_or("shared decode")?;
    let shl = sl.iter().find(|x| x.2 >= consts + 0x100).ok_or("shared literals")?;
    // fin form: no DOUTU (per-pixel program from the 0xed entry), no literals
    let u = fu.unwrap_or((0, 0));
    let usc_va = if fu.is_some() { USC + ((u.0 as u64) << 2) } else { 0 };
    let mut usc = if fu.is_some() { rd(usc_va, 0x40).ok_or("usc")? } else { vec![] };
    let mut lits = lit.map_or(vec![], |l| rd(l.2, l.1 as usize).unwrap());
    let mut pix_words: Option<Vec<u32>> = None;
    for (k, v) in a.iter().enumerate() {
        if v == "--usc" {
            let t = std::fs::read_to_string(&a[k + 1]).map_err(|e| e.to_string())?;
            usc = t.split(|c: char| c == ',' || c.is_whitespace()).filter(|x| !x.is_empty()).map(|x| u32::from_str_radix(x.trim_start_matches("0x"), 16).unwrap()).collect();
        }
        if v == "--pix" {
            let t = std::fs::read_to_string(&a[k + 1]).map_err(|e| e.to_string())?;
            pix_words = Some(t.split_whitespace().map(|x| u32::from_str_radix(x.trim_start_matches("0x"), 16).unwrap()).collect());
        }
        if v == "--lits" {
            lits = a[k + 1].split(',').map(|x| u32::from_str_radix(x.trim_start_matches("0x"), 16).unwrap()).collect();
        }
    }
    let ubo_va = ub.2 & !0xff;
    let vs_end = (0..0x100).find(|&k| rd(smelt_cmd::fixed::U_VS + 4 * k, 1).unwrap()[0] == 0x8000_031c).ok_or("vertex end")?;
    let pix_end = (0..0x100).find(|&k| rd(smelt_cmd::fixed::U_PIX + 4 * k, 1).unwrap()[0] == 0x8000_031c).ok_or("pix end")?;
    let j = TexJob {
        usc,
        usc_va,
        doutu_hi: u.1,
        frag: FragJob {
            lits,
            ubo: (ubo_va, (0..ub.1).map(|i| (ub.2 & 0xff) as u32 + 4 * i).collect()),
            desc: 0x80_0002_0c00,
            desc_ao,
            shared_lits: rd(shl.2, shl.1 as usize).unwrap(),
            vs_outputs: pl.prog.vs_outputs,
            doutu: fu.is_some(),
        },
        ubo_words: rd(ubo_va, 16).ok_or("ubo")?,
        texels: smelt_cmd::texjob::own_texels(),
        tex_va,
        desc_words: rd(0x80_0002_0c00, 8).ok_or("desc")?.try_into().unwrap(),
        vs: rd(smelt_cmd::fixed::U_VS, vs_end as usize + 1).unwrap(),
        pix: smelt_cmd::texjob::PixProg {
            usc: pix_words.clone().unwrap_or_else(|| rd(smelt_cmd::fixed::U_PIX, pix_end as usize + 1).unwrap()),
            desc: rd(PDS + 0x1db80, 4).unwrap().try_into().unwrap(),
            code: rd(PDS + 0x1dc00, 4).unwrap(),
            douti: rd(PDS + 0x1dc80, 6).unwrap(), // the whole 6-word DOUTI block (TARGET4-NOTES 15)
            ie: rd(0xed_0000_0d10, 4).unwrap().try_into().unwrap(),
        },
        image: smelt_cmd::texstate::sampled_image(4, 4, tex_va, smelt_cmd::texstate::Format::Rgba8, "rgba", None)?,
        sampler: smelt_cmd::texstate::Sampler { border: 4, ..Default::default() },
        sync: base.parts["TA"][0xa0 / 4],
        state_record: base.parts["TA"][0x18 / 4] as u64 | ((base.parts["TA"][0x1c / 4] & 0xff) as u64) << 32,
        spm: 0x80_0000_0000 | rd(0xf0_4001_0028, 1).ok_or("spm")?[0] as u64,
    };
    let out = tex_job(&j, &pl, &alloc, &page0)?;
    let dd = assemble::diff(&out, &base);
    for (k, n, first) in assemble::by_buffer(&base, &dd) {
        println!("DIFF {k}: {n} words (first {first})");
    }
    println!("TOTAL {} words differ", dd.len());
    if let Some(o) = a.get(3).filter(|x| !x.starts_with("--")) {
        assemble::write_tri(&out, Path::new(o))?;
    }
    Ok(())
}
