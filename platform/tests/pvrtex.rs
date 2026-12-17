//! pvrtex blocks against vendor dumps, word for word. Vendor bytes stay in the scratchpad: SMELT_CAP23 = cap23 fit
//! `out` folder (b_none, b_u), SMELT_K02 = rawtex k02rep folder (tri_va.bin of the q/g runs). Skipped when unset.
use smelt_cmd::texstate::{Allocator, Format, Sampler};
use smelt_platform::pvrtex::*;
use smelt_shaderc::sample::{Coord, Form, Lod, Use};
use std::collections::BTreeMap;

fn load(p: &std::path::Path, hdr: usize) -> BTreeMap<u64, Vec<u32>> {
    let d = std::fs::read(p).unwrap();
    let (mut o, mut m) = (0, BTreeMap::new());
    let q = |o: usize| u64::from_le_bytes(d[o..o + 8].try_into().unwrap());
    while o + hdr <= d.len() {
        let (va, n) = (q(o), q(o + 8) as usize);
        o += hdr;
        m.insert(va, d[o..o + n].chunks(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect());
        o += n;
    }
    m
}
fn rd(m: &BTreeMap<u64, Vec<u32>>, va: u64, n: usize) -> Vec<u32> {
    let (b, w) = m.range(..=va).next_back().unwrap();
    let i = ((va - b) / 4) as usize;
    w[i..i + n].to_vec()
}
fn form(lod: Lod) -> Form { Form { coord: Coord::Varying, lod, use_: Use::Output, textures: 1, offset: (0, 0), binding: 0 } }

#[test]
fn cap23_program_desc_and_entries() {
    let Ok(dir) = std::env::var("SMELT_CAP23") else { eprintln!("SMELT_CAP23 not set, skipped"); return };
    for (name, lod) in [("b_none", Lod::None), ("b_u", Lod::Bias { slot: 1 })] {
        let m = load(&std::path::Path::new(&dir).join(format!("{name}.va.ta3d")), 24);
        let (prog, dma) = program(&form(lod)).unwrap();
        assert_eq!(rd(&m, 0xe0_0024_9600, prog.len()), prog, "{name} program");
        assert_eq!((dma.src_off, dma.dst_shared, dma.words), (0, 0, 2));
        let pair = rd(&m, 0x80_0002_0c00, 2);
        let mut a = Allocator::default();
        let (ii, iva) = a.image().unwrap();
        let (si, sva) = a.sampler().unwrap();
        assert_eq!(pair, vec![ii, si], "{name} descriptor pair");
        // 4x4 RGBA8 optimal image (textiling=0): the texels' VA from the dumped entry, the rest built
        let got = rd(&m, iva, 8);
        let va = got[2] as u64 | ((got[3] & 0xff) as u64) << 32;
        let img = smelt_cmd::texstate::sampled_image(4, 4, va, Format::Rgba8, "rgba", None).unwrap();
        assert_eq!(got, img.to_vec(), "{name} image entry");
        assert_eq!(rd(&m, sva, 4), smelt_cmd::texstate::sampler(&Sampler { aniso: 1, border: 4, ..Default::default() }).unwrap().to_vec(), "{name} sampler");
    }
}

#[test]
fn k02_guest_entries() {
    let Ok(dir) = std::env::var("SMELT_K02") else { eprintln!("SMELT_K02 not set, skipped"); return };
    let m = load(&std::path::Path::new(&dir).join("tri_va.bin"), 24);
    // g2 (own_img.set): 4x4 linear RGBA8 at 0x8000371000, 16-byte rows, sampler as the vendor's; pair 0x1002/0x04000ffe
    let tex = GuestTexture { buf_va: 0x80_0037_1000, buf_size: 0x1000, offset: 0, width: 4, height: 4, format: Format::Rgba8, pitch: 16, levels: 1 };
    let d = plan(&form(Lod::None), &tex, "rgba", &Sampler { aniso: 1, border: 4, ..Default::default() }, &mut Allocator::default()).unwrap();
    assert_eq!(d.image, [0x1806_029c, 0xc00, 0x37_1000, 0x4000_c080, 0, 0, 0, 0]); // own_img.set, ran in g2 (PASS)
    assert_eq!(rd(&m, d.sampler_va, 4), d.sampler.to_vec(), "sampler entry of k02");
    assert_eq!(rd(&m, 0x80_0002_0c00, 2), d.desc_pair.to_vec(), "descriptor pair of k02");
}

#[test]
fn refusals() {
    let mut f = form(Lod::None);
    f.coord = Coord::Computed;
    assert!(program(&f).is_err());
    let tex = GuestTexture { buf_va: 0x80_0037_1000, buf_size: 0x1000, offset: 0, width: 4, height: 4, format: Format::Rgba8, pitch: 16, levels: 2 };
    assert!(plan(&form(Lod::None), &tex, "rgba", &Sampler::default(), &mut Allocator::default()).is_err());
}
