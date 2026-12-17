//! pm3_words SPM_HEX: the pass words of the iOS 3-target layout (c0 BGRA8 clear+store, c1 RGBA16F and c2 R32F
//! memoryless clear) at 32x32, next to the one-target words, for patching a rawtex input (ios3pm/pm3). Our rules only.
use smelt_cmd::passes::*;

fn main() -> Result<(), String> {
    let spm = u64::from_str_radix(std::env::args().nth(1).ok_or("SPM address")?.trim_start_matches("0x"), 16).map_err(|e| e.to_string())?;
    let spm1 = u64::from_str_radix(std::env::args().nth(2).unwrap_or("8000373000".into()).trim_start_matches("0x"), 16).map_err(|e| e.to_string())?;
    let c0 = Attachment { format: AttFormat::Bgra8, load: LoadOp::Clear, store: true, memoryless: false, clear: [0xff40_0000, 0] };
    let one = [c0];
    let three = [
        c0,
        Attachment { format: AttFormat::Rgba16f, load: LoadOp::Clear, store: false, memoryless: true, clear: [0; 2] },
        Attachment { format: AttFormat::R32f, load: LoadOp::Clear, store: false, memoryless: true, clear: [0; 2] },
    ];
    for (n, a, s) in [("one", &one[..], spm1), ("three", &three[..], spm)] {
        let e = |x: smelt_cmd::Error| format!("{x:?}");
        let hex = |w: &[u32]| w.iter().map(|x| format!("{x:08x}")).collect::<Vec<_>>().join(" ");
        let lay = tile_layout(a).map_err(e)?;
        let cs = clear_setup(a).map_err(e)?;
        println!("{n} offsets {:?} words {} d3_0x10 {}", lay.offsets, lay.words, (lay.words - 1) / 2);
        println!("{n} tile_mask {:08x}", tile_mask_word(a).map_err(e)?);
        println!("{n} eot_desc {:08x}", eot_desc_word(a).map_err(e)?);
        println!("{n} prbg_code {}", prbg_code(a).map_err(e)?.map(|c| hex(&c)).unwrap_or("none".into()));
        println!("{n} ed_bit27 {}", ed_word2(0, a) >> 27 & 1);
        println!("{n} second_dma_or {:08x}", second_dma_word(0, a));
        println!("{n} clear_words {:?} dma2_dest {:?} clear_values {}", cs.clear_words, cs.dma2_dest, hex(&cs.clear_values.words));
        println!("{n} eot_linear {}", hex(&eot_program_t(a, None, true).map_err(e)?.words));
        println!("{n} pr {}", hex(&pr_program(a, 32, 32, s).map_err(e)?.words));
    }
    Ok(())
}
