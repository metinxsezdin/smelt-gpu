# Float, constants, compare/select, branches: capture batch 5 (offline prep, 2026-12-17, nothing run)

Tags as in ISA-ALU-NOTES: [meas] read from vendor code, [fit] rule fitted on data that includes what it explains,
[test] predicted on held-out shaders with a rule fixed beforehand, [guess] not supported by a count.
Scripts in `pvr/tools`: `flt_lib.py` (f32 model, frozen rules, finder fallback, op-group rule), `flt_gen.py` (batch),
`flt_ana.py` (analysis, also tests on batch 4), `flt_capture.sh` (phone run, NOT run). Data in scratchpad `flt/` only.

## 1. What the existing captures already settle (batch 4 `SP/alu`, fragment batch 2, batch 1)
- **Compute float groups use the fragment float layout** [test]. Rules frozen in `flt_lib.py` BEFORE scoring:
  slots A = bits 6, 12, 20; B = 22, 32, 38; C = 14, 21, 25 (ISA-FRAG-NOTES 3.3); mul = A*B, add = A+C, fma = A*B+C;
  dst = 4, 16, 24 (batch 4 training fit); the smaller register goes to B (mul) / C (add), the larger to A.
  `flt_ana.py --float-rules SP/alu/out SP/alu/spv/spec.json`: **9 of 12** batch 4 float held-outs byte for byte
  (fadd 3/3, fmul 3/3, fma 2/3, fmac 1/1). Misses: fma_3675 (no 3-word training group), fmul16 x2 (weight 8 unknown;
  the fit shows 19 or 33 for dst w8 and 40 for B w8, not separated). Caveat: the lo/hi order was first seen on a fit that
  included held-outs; the tool picks it from training pairs, but several families had 0 informative pairs (default lohi).
- **Group length (1, 2 or 3 words) depends on the registers, not only on the shell** [meas]: fadd_623 is 1 word and
  fmul_623 2 words in the same shell. The fragment bits above bit 31 (negate 47/52, min/max 44/48/53) can only exist in
  2-3 word forms. The batch therefore reuses batch 4 rows whose fadd was 2-3 words.
- Negate: batch 4 fnadd (negate the lower register, slot C) is bit **44** in `0808 4xxx` forms and bit **55** in `080a`
  forms [meas], not the fragment bit 52. fnmul uses 47 [meas]. `a*b+c` contracts to fma, `precise` does not [meas].
- **Constants are outside the dump** [meas]: every batch 4 dump has only mappings <= 0xb000 (dumpsmall keeps <= 64 KiB);
  HANDOVER found the integer K at +0x0c of a 128 KiB mapping with `dumplib.c` (<= 4 MiB, includes dmabuf). The constant
  shaders of this batch are dumped with the unchanged `dumplib.c`.
- Fragment constant table (2.0->0, 1.0->1, 0.5->2, 0.25->6, 0.3->8, 0.125->9, 0.75->13) [fit, fragment code]; whether
  compute uses it is predicted below.
- Compare/select, branches, loops: no capture beyond batch 1 single programs (fmin/fmax differ in bit 40, imax/umax in
  10, 11, 23; one `sel`) - nothing decodable. Loads: `--loads` gives C (61-63) = store register of the first loaded element
  in only 74 of 255 batch 4 load groups [fit], so C is not simply the destination; the split loads around dead r_m make
  the element mapping uncertain. Left to the optional ld2 family.
- **Integer self-test of the new tool** (`flt_ana.py --int-selftest SP/alu/out SP/alu/spv/spec.json`): fitting only
  batch 4 training groups of one length recovers dst 19, 41, 53, 59 (4/4 weights), add a 15, 38, 37, b 6, 16, 17, 36 (4/4),
  mul a 42, 61, 57 and dst 19, 41, 53 (weight 8 absent in that training set). Held-out integer groups: fit 3/10,
  frozen rules + shell flags 9/10 (alu_ana2 `--rules` integer part was 7/11).

## 2. Batch 5 (`flt_gen.py SP/flt/spv`): 60 main runs + 47 optional, UI shaders first
Shell = batch 4 (`r_k = v[b+32k]`, `v[b+256+32k] = o_k`, o_m = expression) on batch 4 rows, so each new op has a batch 4
capture with the same shell and registers and differs from it in the op only. Inputs: the patched comp fills the buffer
with small dyadic floats (`flt_lib.pat_word`), so expected results are exact; each run writes `NAME.res` and is checked
against `NAME.exp` (tolerance 0, except 0.3 and mix: 1-4 ulps, mediump: 8192 ulps = f16, unpackHalf: not checked).
All 107 compile with NDK 29 glslc, pass spirv-val and an opcode check (no folding, no unwanted Fma, branches kept with
`[[dont_flatten]]`); failures 0.

| Main family | n (held out) | Settles |
|---|---|---|
| fsub | 6 (2) | negate of each slot |
| fmin, fmax | 4 + 4 (1 + 1) | min/max op bits |
| hadd, hmul, hfma (mediump), hpack, hunpack | 5 | does RelaxedPrecision give f16 forms; f16 conversion |
| fsat (clamp 0..1) x2, fmix, ffloor, ffract | 5 | UI helpers: saturate bit, floor/fract groups |
| fmulk (2.0, 0.75, 0.5, 0.25, 0.125, 4.0, 3.0, -0.5), faddk (0.5, 0.3) | 10, dumplib | constant table / bank |
| fsel `f(i)<f(j) ? r_k : r_l` | 6 (2) | compare + select register fields |
| fcmp le, gt, eq, ne; icmp ult, slt (row of fsel 0) | 6 | compare op bits, float vs int |
| b2f `a<b ? 1.0 : 0.0` | 2 | select with constants |
| br_if L = 1, 2, 3, 5 (+ 4 held out) | 5 | branch / if-conversion, offset field |
| br_else E = 1, 2, 4 ; br_st (store in branch) L = 1, 3 | 5 | else jump, predicated store |
| base, fadd_623 (repeat batch 4) | 2 | determinism control |

Optional (`order_optional.txt`, run with OPTIONAL=1): fadd16/fma16 (12, weight-8 fields), iaddk 1000/0x12345678 with
dumplib (2), fcmp ge, icmp ieq, isel x5, b2u (8), br_if 6-8, br_else 3 (4), loops (10: body length 1-6, mask 3/15, break,
count down), ld2 two-block loads into registers 1-12 (11).

### Pre-registered predictions (`SP/flt/spv/predictions.json`, sha256 `f8394ac677bf38096fd3415a9bd691160f0b24de25b4416c1276eea663120b21`)
Written before any capture; the run script refuses to run if the file changes, `flt_ana.py` only reads it.
- fsub = batch 4 fadd group of the same row + one negate bit: subtrahend in C (lower register) -> 44 (55 in `080a`
  forms), in A (higher) -> 47 [guess from fnadd/fnmul].
- fmin = fadd row + bits 17, 44, 53; fmax = fmin + 48 (fragment rule).
- Constants in the fragment table: low 3 bits of slot B (fmulk) / C (faddk) = fragment index. Others: the f32 word is
  found in a dumplib mapping.
- br_if: L <= 2 if-converted (no branch), L >= 3 a real branch [guess]; br_else/br_st/loops: a branch.
- ld2: the second load's C = store register of element p (mod 8). base and fadd_623 identical to batch 4.
Field fits (fsel, f16, held-outs) are scored by `flt_ana.py` on training rows only, with batch 4 rows as extra training.

## 3. comp.c change (patch, applied to a COPY in `SP/flt/build`, repository file untouched)
Stock comp memsets the buffer to 0 and prints v[1], v[7], v[1023] (all inputs / unwritten): every batch 4 RESULT was 0.
`flt_gen.py --patch-comp comp.c OUT.c` makes two exact replacements (fails if comp.c changed):
```
- memset(p, 0, 4096);
+ for (int i_ = 0; i_ < 1024; i_++) { int k_ = (i_ * 37 + 11) % 251 - 125; float f_ = k_ ? k_ / 16.0f : 0.0625f; memcpy(&p[i_], &f_, 4); }
- CK(vkQueueWaitIdle(q));
+ CK(vkQueueWaitIdle(q)); { const char *o_ = getenv("PVRBUF"); FILE *g_ = o_ ? fopen(o_, "wb") : 0; if (g_) { fwrite(p, 4, 1024, g_); fclose(g_); } }
```
Built offline with NDK 29 clang (comp_flt, libdumpsmall.so, libdump.so from unchanged sources): OK.

## 4. Run (not run)
`sh pvr/tools/flt_capture.sh` (main 60), `OPTIONAL=1 ...` (+47). Per run: libikernel = 0, uptime before/after logged
(`SP/flt/out/runlog.txt`), uptime must not go down, exit 0 within 20 s, RESULT and no FAIL, dump and result non-empty,
numeric check (mismatch logged; STRICT=1 stops). Stops at the first error; rerun resumes (`NAME.ok`). Phone directory
`/data/local/tmp/pvrflt`, removed at the end and on any stop. Then `flt_ana.py SP/flt/out SP/flt/spv SP/alu/out`
writes `SP/flt/analysis.txt`.
