# Mesa Volcanic csbgen XMLs against our captures

## 2026-12-18: texstate, pbestate, cdm (offline; XMLs in scratchpad mesa3/ and mesa/, MIT, not in git)

Rules: a Mesa field is a hint ([mesa]); it counts as decoded only where our captures confirm it (>= 3 values, every
capture explained). Bit numbers are Mesa's 64-bit word bits; ours are 32-bit words of the 8-word image entry
(+0 = bits 0-31, +4 = 32-63, +8 = 64-95 ...), so Mesa IMAGE_WORD0 = our +0/+4, IMAGE_WORD1 = +8/+0xc, IMAGE_WORD2 = +0x10/+0x14.
Only the two XML files named texstate/pbestate/cdm carry fields we use; ipf.xml (control stream / primitive format
words) and lls.xml (buffer sizes: CDM resume 72, TA state 468, USC shared regs 16384) were not compared.

### Image state (texstate IMAGE_WORD0 / WORD1 / WORD2, STRIDE_IMAGE_WORD1)
| Field | Mesa bits | Ours | Verdict |
|---|---|---|---|
| textype | 0-2 (1 = 2D, 4 = STRIDE) | layout 0-2: 1 twiddled, 4 linear | agree: 2D = 1, STRIDE = 4 (both seen in every texture and target run). 4 means "stride image", so linear is a stride image |
| swiz3..swiz0 | 3-14, 3 bits each, 0-3 channel, 4 one, 5 zero | 3-14, same codes (R 12-14) | agree, confirmed (R8 000r, BGRA8 2103, RG8 01 0 1, A8, rgba): explains target +0 bit 7 -> 13 for BGRA8 |
| texformat | 15-22 (8 bits) | format field at 15 | agree for 5 formats: U8U8U8U8 12 (RGBA8/BGRA8), U8 0 (R8), U8U8 7 (RG8), F16F16F16F16 28, F32 18 (R32F). 10-bit targets: our "0x07 at bit 16" is 14 at bit 15 = A2R10B10G10, and A2B10G10R10 is the same format with swapped swizzle (confirmed, 2 targets). ASTC 4x4: ours 0x62 = 98, Mesa ASTC_4x4 = 94 (98 = ASTC_6x6): **conflict, 1 capture** |
| minlod | 23-34 | not seen (our W-1 sits at 27-40) | conflict in layout: see size |
| width / height | 35-48 / 49-62 | W-1 at 27-40 (low 5 bits in +0, rest in +4), H-1 at 42-55 | **conflict** (Mesa fields 8 and 7 bits higher, contiguous; ours measured on 4x4..64x64 and 780x1740). Ours stands; Mesa Volcanic is not this hardware's layout for the size fields |
| texaddr | 0-45, shift 2 | VA direct: +8 = low 32, +0xc bits 0-7 = VA 32-39 | **conflict** in shift (we store the address unshifted) |
| alpha_msb | 62 | +0xc 0x40000000, copied, always set | agree by position; never seen 0, stays copied |
| stride (STRIDE image) | 46-60 (15 bits) | +0xc bits 14-31 = texels - 1 (RG8 pitch 0x20 -> 15) | agree on start bit 46; width conflict: ours allows 18 bits (MAX_ROW_TEXELS 1<<18), Mesa 15 bits and bit 61 mipmaps_present. Rows > 32768 texels would set bit 61 [mesa]; unchecked |
| mipmaps_present / depth / border | 61 / 48-58 / 46 | +0xc bits 29 / 16-26 / 14 | new: never set in captures. Optimal 8x8+ entries have +0xc 0x40002000 / 0x4000a000: bits 13 and 15 = Mesa 45 (texaddr top bit) and 47 (unnamed gap) |
| baselevel / twocomp_gamma / num_mip_levels | WORD2 0-3 / 4-5 / 10-13 | +0x10 = 0 / 0x100 / 0x200 | **new**: ours use bits 8 and 9, which Mesa leaves unnamed (0x100 for R8, R32F, swapped BGRA/10-bit, 0x200 for RG8, 0 for RGBA8, RGBA16F); mip levels and gamma never captured |

### Sampler (SAMPLER_WORD0 = our words 0/1)
| Field | Mesa bits | Ours | Verdict |
|---|---|---|---|
| dadjust | 0-12, 5.8 fixed, zero = 4095 | 0xfff + bias*256 | agree (bias values captured; zero 0xfff) |
| minlod | 13-24 | 0 | agree only as zero (never varied) |
| maxlod | 25-36, 4.8 fixed | lod = 2*maxlod at bit 32 | agree: our 5-bit field is the top bits of Mesa's (0.5 steps); finer steps unseen |
| anisoctl | 37-39 (1 = x2 .. 4 = x16) | log2(aniso) at 37 | agree |
| magfilter / minfilter / mipfilter | 40-41 / 42-43 / 44 | 40 / 42 / 44 | agree, confirmed |
| addrmode_u / v / w | 45-47 / 48-50 / 51-53 (0 repeat, 1 flip, 2 clamp edge, 4 border) | 45 / 48 / 51, same codes | agree, confirmed (all four modes) |
| non_normalized_coords | 56 | bit 24 of word 1 | agree |
| cmp_mode, lumakey, lumakey_alphamult, cemedge_dontfilter | 57-59, 54, 55, 63 | not captured | new: [mesa] only |
| border colour | not in these XMLs | word 2 = border >> 1 | ours only |

### Render target / PBE
| Word | Mesa | Ours | Verdict |
|---|---|---|---|
| target image state (+0, +0x10) | same IMAGE_WORD layout | same fields as the texture entry (format at 15, swizzle 3-14, 4 linear) | agree: the target state is an image entry (matches TARGET-NOTES 6.3) |
| FBC word 0xec00000004, bits 9-12 | none | 6 RGBA8, 7 10-bit, 9 R32F = texformat >> 1 (12, 14, 18) | new: not a PACKMODE (those would be 0, 0xc, 0x2f); it is the image format halved, bit 18 = R first |
| PBE state word | only STATE_WORD0 address_low (bits 0-31, shift 2) and enums PACKMODE, SOURCE_FORMAT, SOURCE_POS | 3D +0xf8 bits 17/11 (BGRA8), others copied | no field list: the word layout is not in this XML |
| PACKMODE enum | U8U8U8U8 0, F16F16F16F16 8, A2R10B10G10 0xc, R10B10G10A2 0xd, F32 0x2f | unknown where it is | hint only: not found in any captured word yet |
| SOURCE_FORMAT / SOURCE_POS | 0 F16 per channel, 1 8-bit/raw; start bit 0/32/64/96 | colour DMA ao / "tuple" forms 90004004, 9000a004, 90000001 | hint: possibly the end-of-tile/PBE emit words, not shown |

### Compute (cdm.xml, CDMCTRL KERNEL0..9)
Our block is 8 words. Counting Mesa's fields, a non-indirect kernel block is K0, K1, K2, K3-K5, K8, K9 = 8 words
([mesa], inferred: K6/K7 are the indirect address and K0 bit 29 indirect_present). That puts our word 6 at KERNEL8 and our word 7 at KERNEL9.
| Our word | Mesa field | Ours | Verdict |
|---|---|---|---|
| K0 bit 0 / 1-6 / 7-11 / 12-18 | usc_target / pds_data_size / pds_temp_size / usc_unified_size | usc_target 1, data size ceil(words/4) (1, 2, 3 measured), temps 1, unified 1 (0x1081, one value) | agree for data size (3 values); other three one value each: [mesa] only |
| K0 bits 30-31 | block_type 0 kernel, 1 link, 2 terminate | 0 kernel; tail "type-3" blocks 0xc8000002 / 0xd8000002 | **conflict**: Mesa has no type 3; our write-back K0 = 0x4 (type 0) |
| K1 bits 4-31 / 2-3 | data_addr shift 4 / sd_type (0 none, 1 PDS, 2 USC) | offset / low bits 0 kernel, 0x4 type-3, 0xa write-back, 0x2 shared | agree for sd_type: none/PDS/USC = 0 / 1 / 2 explain 0, 0x4, 0x8 (3 values). Bit 1 (set in shared, write-back, second type-3) is unnamed |
| K2 bits 4-31 | code_addr shift 4 | code offset | agree |
| K3 / K4 / K5 | workgroup_x / y / z (32 bits) | x - 1 measured 0, 1 (4 by run result), y/z only 0 | agree for x; y/z unseen |
| word 6 = KERNEL8 | max_instances bits 25-31 | shared 0x02000001 / 0x02000004, write-back 0x02000001, type-3 0x10000000, kernel 0x1000 / 0x80001001 | hint: top 7 bits read 1, 1, 8, 0, 64; other bits (0, 2, 12) unnamed. **Not decoded**: no value explained |
| word 7 = KERNEL9 | workgroup_size x/y/z at 20-29 / 10-19 / 0-9 | (size x - 1) << 20 | agree for x (value 31 only); y/z fields are where the refused y/z != 1 sizes go |

### Refused items: where Mesa points, what a capture confirms
- **Optimal/twiddled textures >= 8x8**: Mesa has no field for an indirect or compressed address in IMAGE_WORD1; it only says +8/+0xc hold texaddr (shift 2) and that bit 46 is border, 47 unnamed. Our entries have +8 = 0x10000000 and +0xc bit 13 = Mesa texaddr bit 45, the same pattern as FBC target states (+8 = 0, +0xc bit 13 = FBC, address in the 0xec00000000 table). So look in the FBC table for the texture VA. Capture: one optimal 16x16 texture with the 0xec00000000 page dumped; the entry should hold the VA (`800036f1`-style). Also vary size to see which of bits 13/15 moves.
- **c0 load**: nothing in these XMLs; but the load reads the target as a texture, so the copied image + sampler entry (target state + 0x40) should decode with the fields above. Check offline: run the captured copied sampler through the table (point filter, clamp, non_normalized_coords bit 24 expected). No capture needed first.
- **10-bit target build**: image word is explained (texformat 14, swapped swizzle). Missing: 3D +0xf8 and USC pbe-emit words. Mesa hint: PACKMODE A2R10B10G10 = 0xc. Capture: the 3D command of A2R10G10B10 next to RGBA8 (0), RGBA16F (8), R32F (0x2f); a field taking those three values is PACKMODE.
- **Compute word 6**: Mesa names KERNEL8 max_instances (bits 25-31), and the values we have (0, 1, 8, 64) are not explained. Capture: same kernel at group size 16/64/128 and x 3/7/64 with push 4/16/128 B; if the top 7 bits follow one of them it is max_instances. K0 fields (temps, unified) need a vendor kernel with different register use.
- **Mip levels, sRGB, compare samplers**: Mesa names num_mip_levels (+0x10 bits 10-13), mipmaps_present (+0xc bit 29), baselevel, twocomp_gamma (bits 4-5), cmp_mode (word 1 bits 25-27); one mipmapped texture, one sRGB R8/RG8 and one shadow sampler capture.
