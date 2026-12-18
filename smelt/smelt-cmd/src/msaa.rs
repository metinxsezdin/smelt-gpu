//! MSAA sample-count fields (pvr/MSAA-NOTES.md, capmsaa1: 14 vadump captures, samples 1/2/4/8). Only fields whose
//! rule explains >= 3 values in every capture are here; everything else that moves with samples, resolve or storeOp
//! (end-of-tile store groups, PDS words, 0xed00000d18, 0xda000200c8) is a measured lookup in the notes, not built.
//! Sample counts never captured are refused by name. The builders do not call this yet (refusal `MsaaNotWired`).

/// Why an MSAA word cannot be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MsaaRefusal {
    /// Only 1, 2, 4 and 8 samples were captured (capmsaa1); any other count is not encoded.
    SampleCountNotCaptured(u32),
    /// The command builders have no sample-count input yet; MSAA jobs are refused before any word is written.
    MsaaNotWired,
}

/// log2 of a captured sample count.
pub fn log2_samples(samples: u32) -> Result<u32, MsaaRefusal> {
    match samples {
        1 => Ok(0), 2 => Ok(1), 4 => Ok(2), 8 => Ok(3),
        s => Err(MsaaRefusal::SampleCountNotCaptured(s)),
    }
}

/// VDM control stream +0x38 (`UNKNOWN_VDM_038` = 1 at one sample): sample mask (1 << samples) - 1
/// [meas capmsaa1 14/14: 1, 3, 0xf, 0xff; resolve, storeOp and attachment count do not change it].
pub fn vdm_sample_mask(samples: u32) -> Result<u32, MsaaRefusal> {
    log2_samples(samples)?;
    Ok((1u32 << samples) - 1)
}

/// FBC table entry word +4 of an attachment image: bits 29-30 = log2(samples of that image), other bits unchanged
/// [meas capmsaa1: every entry of 14 captures, 3 attachments included; a 1-sample resolve target keeps 0].
pub fn fbc_word_samples(word: u32, samples: u32) -> Result<u32, MsaaRefusal> {
    Ok(word & !(3 << 29) | log2_samples(samples)? << 29)
}

/// SPM texture state +0x10 (page +0x30): bits 6-7 = log2(samples), other bits unchanged [meas capmsaa1 14/14].
pub fn spm_state_10_samples(word: u32, samples: u32) -> Result<u32, MsaaRefusal> {
    Ok(word & !(3 << 6) | log2_samples(samples)? << 6)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn captured_words() {
        // (samples, 0xeb00002038, 0xec00000004, 0xf040010030) from capmsaa1 m2v_a1_s{1,2,4,8}
        for (s, m, f, t) in [(1, 1, 0x8a00_0c00, 0x100), (2, 3, 0xaa00_0c00, 0x140), (4, 0xf, 0xca00_0c00, 0x180), (8, 0xff, 0xea00_0c00, 0x1c0)] {
            assert_eq!(vdm_sample_mask(s), Ok(m));
            assert_eq!(fbc_word_samples(0x8a00_0c00, s), Ok(f));
            assert_eq!(spm_state_10_samples(0x100, s), Ok(t));
        }
        // a3_s2: attachments 1 and 2 entries, SPM word 0x40
        assert_eq!(fbc_word_samples(0x8a04_1c00, 2), Ok(0xaa04_1c00));
        assert_eq!(fbc_word_samples(0x8a00_1200, 2), Ok(0xaa00_1200));
        assert_eq!(spm_state_10_samples(0, 2), Ok(0x40));
    }
    #[test]
    fn uncaptured_refused() {
        for s in [0, 3, 16, 32] {
            assert_eq!(vdm_sample_mask(s), Err(MsaaRefusal::SampleCountNotCaptured(s)));
            assert_eq!(fbc_word_samples(0x8a00_0c00, s), Err(MsaaRefusal::SampleCountNotCaptured(s)));
        }
    }
}
