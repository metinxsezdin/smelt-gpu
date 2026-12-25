//! Programs the vendor's compiler made of our own shaders and we use whole. **Their words are not in this repository** (AGENTS.md: no vendor program listings in git, whoever's the shader was):
//! they are read at run time out of files next to iOS's libraries, as iOS's program that loads a picture is. Here stand their names, lengths and a sum over the words, so that no other file passes for one.
//! Two are no programs but pieces of one: the groups behind a read of the tile that unpack it, whose fields are not decoded (`inplacefrag`).
//! Without its file a program is refused by name. `pvr/tools/learn/captured.py` writes the files from the captures.

use crate::Error;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

/// Name, words, [`sum`]. The captures: twins4 `plain_cs_xr_f_bl`, `plain_cs_xr_f`, `plain_dither_xr_f_bl`, `plain_dither_xr_f`, `plain_dither_cl_xr_f_bl`; capblur4 `e_p_w_s`; capnext `l_k`; caprims3 `b_s`, `c_s`; capaddr `e_k`; the pieces: capkeep `cp_k1`, `rr_k1`.
pub const PROGRAMS: [(&str, usize, u64); 12] = [
    ("rounded-product-blended", 63, 0x2599_c5e2_1e7a_9dda),
    ("rounded-product", 62, 0xc117_d0db_24d3_bd62),
    ("dither-blended", 161, 0xb6b8_0862_f9a0_c8ac),
    ("dither", 158, 0x2e52_1d7e_61b4_3be8),
    ("dither-clamped-blended", 170, 0x457d_ae84_dab1_e2ce),
    ("blur-down", 199, 0xed92_71ac_f993_99d5),
    ("luma-boost", 33, 0x8f99_7889_8dfd_dc7e),
    ("rims-box", 316, 0x80db_3735_198c_1b67),
    ("rims-corner", 449, 0xe155_d4c2_7d15_3170),
    ("edr-scale", 147, 0x1c32_7ae4_d055_d3c5),
    ("copy-unpack", 6, 0xcee5_414d_724f_ed1a),
    ("shape-unpack", 2, 0x4bc4_a4b1_31c5_d094),
];

static READ: OnceLock<BTreeMap<&'static str, Vec<u32>>> = OnceLock::new();

/// FNV-1a over the words' bytes, little endian.
pub fn sum(w: &[u32]) -> u64 {
    w.iter().flat_map(|x| x.to_le_bytes()).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// The file of a program in the folder.
pub fn file(name: &str) -> String {
    format!("captured-{name}.bin")
}

/// Reads what `dir` has, once for the process: the names that are there and good. The first folder counts.
pub fn read(dir: &Path) -> Vec<&'static str> {
    READ.get_or_init(|| {
        PROGRAMS.iter().filter_map(|&(name, n, want)| {
            let b = std::fs::read(dir.join(file(name))).ok()?;
            let (words, rest) = b.as_chunks::<4>();
            let w: Vec<u32> = words.iter().map(|c| u32::from_le_bytes(*c)).collect();
            (rest.is_empty() && w.len() == n && sum(&w) == want).then_some((name, w))
        }).collect()
    }).keys().copied().collect()
}

/// The program's words, or why there are none.
pub fn get(name: &str) -> Result<Vec<u32>, Error> {
    READ.get().and_then(|r| r.get(name)).cloned().ok_or_else(|| Error::Unsupported(format!("captured program {name}: its file, {}, is not there or not good (it is kept outside of git)", file(name))))
}

/// For tests: the files of `$PVRSP/captured`. False: none there.
#[doc(hidden)]
pub fn for_tests() -> bool {
    std::env::var("PVRSP").is_ok_and(|d| read(&Path::new(&d).join("captured")).len() == PROGRAMS.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_very_files_are_taken() {
        assert!(PROGRAMS.iter().map(|p| p.0).collect::<std::collections::BTreeSet<_>>().len() == PROGRAMS.len());
        assert!(get("no such program").unwrap_err().to_string().contains("captured-no such program.bin"));
        if !for_tests() { return println!("SKIP: no $PVRSP/captured") }
        for (name, n, want) in PROGRAMS {
            let mut w = get(name).unwrap();
            assert_eq!((w.len(), sum(&w)), (n, want), "{name}");
            // a program ends with the end group, a piece with the end of a group and no program's
            assert_eq!(w.last() == Some(&0x8000_031c), !name.ends_with("-unpack"), "{name}");
            assert_eq!(w[n - 1] >> 31, 1, "{name}");
            w[n / 2] ^= 1;
            assert_ne!(sum(&w), want, "{name}: one bit");
        }
    }
}
