//! Sampled pictures in rows: the image and sampler entries against texstate.rs.

use crate::cap::Cap;
use crate::target::Diff;
use smelt_cmd::texstate::{sampled_image, sampler, Allocator, Format, Sampler};

pub struct Cmp {
    /// The format smelt-cmd does not know, if so: `wrong` is then the difference to BGRA8's entry.
    pub refused: Option<String>,
    pub wrong: Vec<Diff>,
    /// Where the texture lies, if not at the start of a mapping the log shows (how the vendor maps an imported buffer is not known).
    pub address: Option<String>,
    /// W-1, H-1 and row - 1 as the captured entry holds them.
    pub fields: [u32; 3],
}

pub fn compare(c: &Cap) -> Result<Cmp, String> {
    let (w, h) = c.job.tex_size();
    let mut at = Allocator::default();
    let (image, samp) = (at.image()?.1, at.sampler()?.1); // the vendor's first free entries, as smelt-cmd's allocator starts
    let e = c.words(image, 8);
    if e.is_empty() || e.iter().all(|x| *x == 0) {
        return Err(format!("no image entry at {image:#x}"));
    }
    let name = match c.job.str("texfmt") {
        "" => "rgba8",
        n => n,
    };
    let (f, refused) = match Format::by_name(name) {
        Ok(f) => (f, None),
        Err(e) if name == "bgra8srgb" => (Format::Bgra8, Some(e)),
        Err(e) => return Err(e),
    };
    let row = c.texture_row.ok_or("captri printed no row length for the texture")?;
    let va = e[2] as u64 | ((e[3] & 0xff) as u64) << 32;
    let mut wrong = Vec::new();
    // The address is the one input taken from the entry. The picture shows that it is the right one.
    let address = match c.mapping(va) {
        Some(m) if m.va == va && m.len >= row as u64 * h as u64 => None,
        m => Some(format!("texture {va:#x} is not the start of a long enough mapping ({m:x?})")),
    };
    let built = sampled_image(w, h, va, f, "rgba", Some(row))?;
    let mut block = |what: &str, base: u64, b: &[u32], got: &[u32]| {
        if got.len() < b.len() {
            wrong.push(Diff { at: format!("{what}: not in the capture"), built: 0, captured: 0 });
        }
        for (i, (b, g)) in b.iter().zip(got).enumerate().filter(|(_, (b, g))| b != g) {
            wrong.push(Diff { at: format!("{what} +{:#x} ({:#x})", 4 * i, base + 4 * i as u64), built: *b, captured: *g });
        }
    };
    block("image entry", image, &built, e);
    let lin = (c.job.str("filter") == "linear") as u32;
    let a = c.job.num("addr").unwrap_or(0);
    let s = sampler(&Sampler { mag: lin, min: lin, u: a, v: a, w: a, aniso: 1, border: 4, ..Sampler::default() })?;
    block("sampler entry", samp, &s, c.words(samp, 4));
    Ok(Cmp { refused, wrong, address, fields: [e[0] >> 27 | (e[1] & 0x3ff) << 5, e[1] >> 10, e[3] >> 14 & 0xffff] })
}
