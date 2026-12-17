# General back end core (compiler/src/backend/general.rs), 2026-12-17, offline

The compiler today picks whole program shapes that have been proven. This module is the general core that will replace that:
a catalogue of proven groups, a legaliser, register allocation and scheduling. It emits only encodings listed in the catalogue,
and it refuses anything else by name (`Error::Unsupported("backend: ...")`). The main path does not use it yet.

## Files
| File | What |
|---|---|
| `src/backend/general.rs` | Entry point `compile(&Func, &Target) -> Program` (groups, literals, vertex output sources, notes). Fragment and vertex selection. |
| `src/backend/catalogue.rs` | `catalogue()`: 146 forms as Rust data. Each form records the op, the kind and allowed registers of slots A/B/C, the destination, the stage, its `Proof` (Fit / HeldOut / Blind / Gpu) with the source, and the `Enc` encoder built from decoded fields. Also `encode()` and `decode()` (decode uses the catalogue only). |
| `src/backend/legal.rs` | Legaliser and `pick()` (form choice, with slot swaps, negate bits and the vendor slot order). |
| `src/backend/kernel.rs` | Integer list scheduling, interval register allocation over t and R1-R8, and spacers. |
| `src/backend/sim.rs` | Group interpreter. It splits the words into groups, decodes them with the catalogue and runs them on a register file, with no forwarding. |
| `tests/backend_general.rs` | Tests. They include the module with `#[path]` and use `pub use smelt_shaderc::{ir, interp, Error}`. |

## Catalogue (forms per stage and proof)
- **Fragment** (per-draw program, rawtri slot): float mul/add(sub)/fma/min/max with S1-7 and the table constants in the slots
  where they were seen. Destinations: pixel byte, f32 temporary, or byte + f16 half. Also the fcvt move, the abs move from the
  temporary, the half moves, G4 and the end word.
  - Counts: Fit 118, HeldOut 3, Gpu 4.
  - Rows that the old encoder accepted "by class analogy" are left out.
- **Vertex**: the 13 isolated I1 templates from cap13. The A/B/C fields are F1; the destination is temp t0/t1 (bit 41).
  - Counts: Fit 10, Blind 3 (`fma S*R+S` with register steps held out 6/6, `fma R*R+S`, `mul S*R`).
  - Constant-specific templates (R+0.5, R*2, R*R+0.125, ...) carry their constant code and no field.
- **Kernel**: sub/add/mul with bit 45, destination t/R1-R8. Sources are t/R1-R8, and the first source field (3 bits) only reaches t/R1-R7.
  shl/and write t only.
  - Proof: Gpu for t and R5-R8 (ALUOWN). Fit for R1-R4, which come from vendor groups.

## Register limits, and scheduling with no forwarding
- **Fragment**: one f32 temporary. Only the next group reads it, through fma C or the abs move, as in b21/b22.
  - Whether that temporary is a real register or a forwarding path is not settled. Its bits (3/5/8, 2/36) are not the vertex forwarding bits.
  - A value with two computed operands is refused.
- **Vertex**: one group per computed output, into t0/t1, which the output group then reads.
  - A group that reads another group's result exists only through forwarding (TARGET4 8.1), so it is refused.
  - The output groups and the program frame stay in vertex.rs.
- **Kernel**: no spills.
  - Inputs and stored values are precoloured.
  - A destination never shares a register with a source.
  - At least one group sits between a write and a read of the same register. List scheduling fills the gap; if nothing can, a spacer `sub` into a free register is inserted (440 spacers in 3344 groups, random test).

## Legaliser (rounding)
- **fsub** becomes add with a negate bit. **-k** becomes the table constant k with a negate bit.
- Operands are swapped for commutative ops. For min/max this can change only the sign of a zero result when the inputs are +0/-0, which was not measured.
- A constant with no row for its slot goes into a shared literal register. The driver must DMA it: `Program.literals`.
- `fmul(x, ±2^n)` with one use, followed by fadd/fsub, becomes an fma.
  - This is exact unless x*k is subnormal or overflows. Whether the GPU flushes denormals is not measured.
  - No other contraction is made.
- **fma split**: the rule exists (`split_is_exact`), but no current form lets an add read a computed value, so the split is never used.

## Results (`SMELT_FRAGCAP=SP/fragcap SMELT_CAP2=SP/cap2 SMELT_CAP13=SP/cap13 cargo test --offline --test backend_general -- --nocapture`)
- **Catalogue**: all 19000 encodings round-trip through decode.
- **Random IR vs the IR interpreter**, with operands kept out of the subnormal range:
  - fragment: 248/3000 programs compile, 7936 values equal;
  - vertex: 271/3000, 4336 values equal;
  - kernel: 1661/3000, 16893 words equal.
- **Fragment .ll files** (tests/frag): 40 of 44 compile, and all agree with the interpreter.
  - 28 of 30 are identical to the vendor's capture words.
  - b01 differs: the vendor shares f16 halves, while we recompute (same value).
  - b13 differs in slot order only.
  - Not counted as proof: these captures are the ones the field rules were fitted on.
- **Vertex I1 groups re-encoded from fields**: fit 17/17, held out (register steps) 6/6, blind 3/3 byte for byte. 26 of the cap13 groups have no form (fit 17, blind 9).
- **Kernel**: 21/21 groups equal `asm.py alu()`, the generator of the ALUOWN GPU runs.

## Most common refusals (random programs) -> capture wish list, ordered by iOS binds (IOS-SHADER-NEEDS)
1. **ALU groups that read a computed value without forwarding**: add/mul/min/max with a temp in A/B/C, on vertex and fragment. This is needed by 72.6 % of binds, including every vertex matrix transform.
   - Today the vertex side has only the M1 forwarding chain.
   - This one capture family unlocks most of the refusals above.
2. Packed f16 groups and f16<->f32 conversion: 63 % / 59 % of binds.
3. Texture sample with explicit LOD and its result latency or wait mechanism, which sample.rs is working on: 40 %.
4. Compare + select field rules for the select half (fragment): 43 %.
5. A temporary in vertex output groups for chains, i.e. more than two temps (t2+ was never seen).
6. Vertex isolated forms still missing: R*R, S*S, R+S, add S+K, fma with a constant B. These were 9 blind keys with no template.
7. A fragment move of a literal to a byte (f04-f08): a constant channel.
8. Integer forms: a literal operand, and a move (needed when a loaded word is stored from another register).

## For the 13-sample fragment of pipeline 020335d65f
Missing:
- an IR sample op and the sample group forms (with their result register);
- the sample latency/wait (find it in captures, do not assume);
- a weighted sum, which needs **fma reading a sample result register and a running sum** (item 1 above);
- a second output (RGBA16F tile write, ATTACH-NOTES).

The core can take these as new catalogue rows (`Kind::Temp` sources with a register range) once captures prove them.

## Proposed hook-up (not done: other agents own these files)
- In `src/lib.rs`, or inside `backend.rs`: `#[path = "backend/general.rs"] pub mod general;`. The module only needs `crate::ir`, `crate::Error` and `crate::interp`, the last one only in tests.
- `isel::select_fragment` can call `general::compile(f, &Target::Fragment { ao, literal_base: ao + 4, max_words })` first, and fall back to the old path on refusal. b01's half sharing is the one shape the core does not yet do.
- `vertex.rs`: take `Program.vertex_outputs` (`Temp { group, t }`) and put each group just before its output group (bits 16-17 = t + 1).
- Kernel shell (isel::select_shell_kernel / ccown.py): `Target::Kernel { outputs: [(store offset, reg)] }`, with the loaded words in R1-R8.

## Vertex temporaries: values kept for later groups, without forwarding (2026-12-17, offline, existing captures only)
**Rule** (bit n = bit n%32 of word n/32). D = bit 4 + 2·bit 16 + 4·bit 24.

Writers:
- **Bits 8 + 18:** the result goes to internal register I[D]. Only I0 and I1 are seen. The value survives until it is overwritten; reads were seen up to 16 groups later (cap13 a_tmp).
- **Bit 24 without bit 23:** the result goes to attribute register R[D]. Only R4 and R5 are seen, and only when the attribute in that register is dead.
- **Bit 23:** the result goes to output temp T[bit 41][D]. The output group then reads register D with bits 16-17 = bit 41 + 1 (518 of 518 output reads).
- Bit 47 negates the product.

Readers:
- **I[n]:** A with bit 30, B with bit 34, or C with bits 35/36.
- **R4/R5:** A with bit 11, or the plain C field.

"Forwarding" (TARGET4 8.1) turns out to be this I file. It is not a path to the next group only.

**Evidence.** An emulator (SP/fwd/emu6.py) runs the rule and compares against the GLSL values:
- every component containing a nested product: **fit 20/20** (cap8 b/n/x), **held out 40/40** (cap8 m, cap13 a_aff/a_affl/h_s32/h_s32b, and others);
- **one blind miss** (cap8 xb_add0 w). The cause is the C bank: C field 5 was read as R5 where the GLSL needs a shared register. This is not the temporaries rule.

**Open:**
- whether the word-2 copy file (bit 67, select bits 73/76) is separate from I;
- the C bank (S vs R vs constant) in general;
- the one-word compact form;
- writers with bit 8 and no bit 18;
- I2/I3 and R6/R7, never seen.

**In the catalogue** (proof HeldOut; templates are single cap8 x_t3/x_t4 groups):
- `vert.w_mul_SR_I`: mul S*R into I0/I1.
- `vert.w_mul_SR_R`: mul S*R into R4/R5.
- `vert.x_add_RI_T`, `vert.x_add_IR_T`, `vert.x_mul_RI_T`: groups that read I0/I1 next to R4/R5 and write T, with the template's t and D.
- Existing I1 templates read a value kept in R4/R5 through their R slots.
- T destinations now carry t and D (`VertexOut::Temp { group, t, reg }`). vertex.rs's output group must read source register `reg` of file `t`.

**Selection:**
- A value used by later groups must be one mul S*R of leaves. It is kept first in a free R4/R5 (an attribute register no input of the function uses), otherwise in I0/I1, and freed after its last use.
- Everything else is refused by name: a kept value computed from another kept value, other writer ops, I2+, R6+.

**Result:** of 3000 random 2-output vertex programs, 289 compile, 191 of them keep a value. 4624 values equal the IR interpreter; the group interpreter models the I file and the R writes.

## Contraction limited (2026-12-17)
a48954cef083cbd35 showed two cases where `fmul(x, ±2^n) + y` → fma is not exact: overflow with |k| > 1, and a subnormal product with a small addend.

New rule: contract only when **|k| ≤ 1 and the addend is a constant with |c| ≥ 2^-100**. Under that rule:
- a normal product is exact, so one rounding equals two;
- a subnormal product is below 1/8 ulp of c, so both forms give c.

Everything else stays unfused and is refused when no form exists. t_unfused (x·0.5 + 0.25) still compiles. The test checks that x·2 + y and x·0.5 + y are refused.

## 16-bit refusals (census 2026-12-17, 135,490 binds)
- Vertex "8/16-bit integer input" (19.5 %) was never memory: all of it is a ushort `vertex_id` (and, after it, a ushort
  `instance_id`). Lowered now as the 32-bit id AND 0xffff (exact truncation; i16 values are kept zero-extended). Those
  binds now stop at "builtin vertex_id in a vertex program: not decoded" (9.3 %) and vertex `air.dot` (9.1 %). The mask
  has no captured vertex form yet; selection refuses it until one is proven, so no draw-layer id limit is needed.
- Fragment half uniforms (7.4 %) and i16/u16 loads (3.3 %): iw20 proved the vertex form only (the shared DMA delivers
  the half; f16 load group `04909fad 80404008`). No fragment capture exists, so both stay refused. Prepared, not run:
  `pvr/sh/genfh16.py` (4 runs, 3 fit + 1 blind, same data as iw20).
- Vertex `air.dot` (f32): lowered as a0*b0, then fma(ak, bk, t) for k = 1.., which is the vendor's vertex order (M1 rows,
  k06/k07). Each step rounds once in f32, like the vendor chain. Fragment dot is refused by name: the order is not
  measured; the one sample, b22, starts at lane 1. Half dot is refused. Census: vertex air.dot 12,398 binds -> 0;
  those binds now stop at the vertex_id builtin (18.5 % first refusal).
- Vertex id bit selects (mask route): select(((id [& 0xffff]) & K) ==/!= 0, t, f), K = 1 or 2, scalar f32, vertex
  stage, select flags containing nnan + ninf + nsz, becomes fma(t, m, f * mbar). m/mbar come from a driver-supplied
  float4 attribute at `lower::MASK_LOCATION` = 30 (`lower::vertex_mask(i)`: x/y = bit 0/1 of i clear, z/w = 1 - x/y),
  fetched by the same index as any attribute (firstVertex + i, or index + vertexOffset; the pattern repeats every 4,
  so the 16-bit wrap keeps it). The draw side must bind it with entries for every index the draw uses.
  Exactness: the select's own nnan/ninf make an inf/NaN arm poison; nsz makes the zero sign insignificant, the only
  difference left. Census flags: these selects and their users all carry fast (127) and fast_math_enable is set.
  A shader that reads location 30 itself is refused by name. Test: lower::mask_tests (ids 0..7, 0xfffc..0x10003,
  arms +-0, +-3e38). Census: the 9.3 % group now stops at "vertex ALU (general rule not decoded)"; the 9.1 % group at
  "builtin instance_id". Compiles unchanged at 1.0 %.

## State at handover 2026-12-17 (general back end, 16-bit, vertex id / instance id)
Works (checked by `cargo test --offline --release` in compiler/, platform/, smelt/; all green at handover):
- General back end (compiler/src/backend/general.rs, catalogue.rs, legal.rs, kernel.rs, sim.rs): fragment, vertex
  and kernel selection from a catalogue of captured groups; tests in compiler/tests/backend_general.rs compare the
  group interpreter with the IR interpreter and the encodings with captures read at run time.
- Vertex values kept in R4/R5 only inside the fetched attribute words (test vertex_keep_stays_inside_fetched_words).
- Lowering: ushort vertex_id / instance_id = 32-bit id & 0xffff; passes::fold_and folds (x & c1) & c2 (test
  and_of_and_folds_exactly); vertex air.dot = mul then fma in lane order (vendor vertex order M1, k06/k07;
  fragment dot refused, order not measured).
- Mask route (lower.rs id_bit_test / mask_select, test lower::mask_tests): selects on (vertex_id & 1|2) with
  nnan+ninf+nsz become fma with a driver mask attribute at location 30.
- Per-instance loads (passes::instance_loads, test instance_loads_become_attributes): buffer reads at
  instance_id * S + c become attributes with a location that has bit 31 set (passes::instance_attr decodes it).
  Only a structural test; no interpreter test of the per-instance semantics.
Missing on the draw side (nothing binds these yet, so no real draw can use such programs):
- Location 30: a float4 vertex buffer, per-vertex rate, stride 16, entry i = lower::vertex_mask(i), entries for
  every index the draw uses (firstVertex + i or index + vertexOffset).
- Bit-31 locations: the app's buffer at the decoded binding as a vertex buffer with the decoded stride, instance
  step rate (pds.rs `inst`, measured on capture v13 only), float4 or half4 at the decoded offset; with the 16-bit
  mask refuse baseInstance + instanceCount > 65536 at encode. (Interface agreed with the draw-side owner, also in pvr/DRAWS-NOTES.md as a next step.)
Refused and why: half uniforms and 16-bit integer loads in fragment programs (one captured shape, batch fh16; the
first group's destination undecoded); vertex integer and/compare/select (batches vid4/vid2: fields not separated,
blind predictions failed); fragment dot (order not measured).
Census (python3 compiler/tools/census.py ~/idroid-m0/run1, after `cargo build --offline --release --example census`
in compiler/): compiles 1.0 % of 135,490 binds. instance_id route: path_blit_vert draws are 12,305 with
instanceCount 2, 247 with 1, 125 without instancing, so a per-draw constant covers only ~370 binds; the
per-instance attribute route covers all 12,404 and those binds now stop at "buffer/uniform load in a vertex program".
The next vertex blocker (13,174 binds) is large stroke/rect shapes needing vertex min/max, divide, abs and float
compare+select.
Next steps:
1. Draw side: bind location 30 and the bit-31 attributes (smelt/smelt-cmd/src/pds.rs, draws.rs).
2. Run the prepared batch valu4 (vertex min/max, div, cmp+select, abs; 3 fit + 1 blind):
   sh /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/valu4/go.sh (fit), freeze /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/valu4/rules.txt + rules.sha256, then sh /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/valu4/go.sh blind; needs the user's yes.
3. Separate the vertex AND field with /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/vid2 data (TARGET4-NOTES 16) if the integer route is wanted.
Files outside git: /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/fh16b, /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/vid4, /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/vid2, /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/valu4 (captures, rules, generators' output, run scripts);
/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/iw20/push/captri (captri6 build, sha256 593a1f7f..., used by all these batches).

## 2026-12-18: "branch on a value refused above" is lane-aware

The census category "control flow: branch on a value refused earlier" (19,315 first / 30,811 any binds) came from
`depends_on_undef`, which marked a branch condition as undefined when any operand anywhere had any undef lane. Many
conditions are a defined lane of a vector built by `insertelement undef, x, 0` (or a shuffle of one). It is now
lane-aware (`undef_lanes` in lower.rs: extract/insert/shuffle per lane, lane-wise ops per lane, anything else
conservative). No hardware rule involved; test `undef_tests::undef_lanes_follow_lanes`.
Census (run1): this category 19,315 -> 8,548 first, 30,811 -> 17,254 any; compiles unchanged (25,329): the
shaders freed now stop on their real refusals (texture sample consumers, air.dot order, fwidth, 16-bit memory).
What is left is a real dependency on a refused value (placeholder): fwidth, 16-bit memory, dot, mix, sqrt/rsqrt,
8-bit conversions. It disappears when those are solved; no branch/predicate measurement is needed for it.

## 2026-12-18: mix and llvm.fmuladd lowered; the other fragment intrinsics stay refused

- `air.mix` / `air.fast_mix` (f32, f16 as f32): `fma(t, b - a, a)` from the measured fsub (backend FSub, add with
  negate) and fma groups (ISA-FRAG-NOTES 3.3 fit 52/52; FLOW-NOTES 4.2: the vendor's compute mix is sub then fma-like).
  `llvm.fmuladd` = fma (ISA-ALU-NOTES: `a*b+c` contracts to the same words as fma). Test `mix_and_fmuladd_interpreted`.
- Census (run1): `intrinsic air.mix` 1,321 first / 11,531 any -> gone; compiles 25,329 (18.7 %) and drawable 24,386
  (18.0 %) unchanged: every shader freed still has another refusal (fwidth, sqrt/rsqrt, dot, 16-bit memory, 8-bit).
- Still refused, not measured: fragment dot order (one sample, b22); sqrt/rsqrt/fast_* (INTR-NOTES 7: one-word
  0x1a form, bits 17-18 [guess, n=5]); fwidth/dFdx/dFdy (no capture); half loads/stores and 8/16-bit integer loads
  and casts (no capture); f32<->f16 conversion of computed values; u8->f32 conversion.
- Capture batch these would need (not prepared): fragment dot2/dot3/dot4 of two different varyings (lane order);
  sqrt, rsqrt, fast_sqrt, fast_rsqrt of a varying lane (f32 and f16); fwidth, dfdx, dfdy of a varying (f32, f16);
  half uniform loaded from a buffer at offsets 0/2/6; uchar and ushort buffer loads -> float; float -> half -> float
  of a varying.

## 2026-12-18: capintr read; dot, sqrt/rsqrt, dFdx/dFdy/fwidth stay refused

INTR-NOTES 2026-12-18 (capintr: i_dot, i_sqrt, i_sqrt16, i_deriv, i_deriv16; prediction score 1 hit, 1 partial, 3 miss).
No encoder was added: each op needs a field one capture does not separate (dot: a source register above 7 and a
one-word product form; sqrt/rsqrt: channel of each 0x1a group and two extra 2-word 0x1a groups; derivatives: the
x/y direction bit, dFdx = dFdy = 0.25 in the capture). Lowering facts seen: the vendor shares one dot chain over
dot2/dot3/dot4 prefixes; a float16_t() convert before dFdx/dFdy/fwidth leaves the program unchanged.
Only change: the fragment dot refusal text. Census unchanged (25,329 compiles 18.7 %, 24,386 drawable 18.0 %).

## 2026-12-18: m16 captures read, Op::LoadHalf still refused

capintr m16_o0/o2/o6 PASS on hardware (pvr/INTR-NOTES.md 2026-12-18). The half uniform load is a 32-bit word load plus one
extra group for the high half, but the load offset bits and the u16/f16 convert forms are not separable from these 3 captures,
so no encoder was added (no guessing). cargo test 87 pass. Census unchanged: compiles 25,329 binds (18.7 %), drawable 24,386 (18.0 %).

## 2026-12-18: fragment f32 dot lowered (capintr2 s_dotord); 16-bit loads, sqrt, derivatives stay refused

pvr/INTR-NOTES 2026-12-18 (capintr2 + capm16s, 15/15 PASS). Fragment `air.dot` (f32, 2-4 lanes) = mul lane 1, fma
lane 0, fma lanes 2, 3 with the existing fmul/fma forms: s_dotord shows lane 2 added after lanes 0+1 (R 0.5, G 0),
b22 starts at lane 1, capintr i_dot is one prefix chain (lane 3 last). Test `fragment_dot_order_interpreted` reproduces
the measured R = 0.5, G = 0. Half dot stays refused. No new encoding: the half-load offset lives in the PDS address
constant (base + off & ~3, 3 values) and the high-half select is one USC word (`80008400`), but the f16 convert word's
source/format bits are not separable (one sh slot in every run); sqrt/rsqrt and dFdx/dFdy forms are one sample each.
cargo test pass. Census (run1): compiles 25,329 (18.7 %), drawable 24,386 (18.0 %) unchanged: the f32-dot shaders still
hit other refusals (half dot, rsqrt, fwidth, 16-bit memory); remaining `air.dot` refusals are f16.

## 2026-12-18: capintr3 read; sqrt/rsqrt, dFdx/dFdy/fwidth, LoadHalf, dot fields stay refused

pvr/INTR-NOTES 2026-12-18 (capintr3, 24/24 PASS; score 10 hit / 9 partial / 5 miss). No encoder added: the lane and varying
location sweeps give identical USC and DOUTI words (the vendor compacts the used component), so no op field got a second
value; sqrt/rsqrt program shape depends on the consumer (n = 1 per shape); dest channel B is not one field; f16 sqrt n = 1;
the half's DMA slot takes only 2 values and the float group / store bits are unexplained. A whole per-pixel program for
these shapes (start words a0111x0c, output tails) is not in the compiler and would be a template: refused.
No code change. Census (run1, fresh baseline with the parallel vertex work): compiles 25,583 (18.9 %), drawable 24,625
(18.2 %), unchanged by this entry.
Next capture (proposal): lane sweep with all four lanes live (so the vendor cannot compact), sqrt/rsqrt -> output in R/G/B/A,
half uniform with the float before and after it at 3 distances.

## 2026-12-18: program frame fit (offline); no general assembler yet

Scripts: `$PVRSP/frame/frame1.py`, `frame2.py` (not in git). Only `$PVRSP/intrdec` carries per-pixel programs split into
groups (65 programs: capintr2, capintr3, m16, plus the earlier intr runs); the other capture families have no group split.
**Rules that hold in every capture where they apply:**
- Tail = `800101dc` (or `0000029c 80xx0000` when the colour comes straight from an iterator / one-word 0x1a result) | one
  write word | `8000031c`: 65/65. The write word is the existing `WRITE_WORDS` table (form + open bits); new forms seen:
  `801370aa`, `801274aa`, `801270aa`, `83126c6a`, `805264ea` (each tied to one consumer shape, not separated).
- Start word `a011140c` base (f32 iteration, one varying): 14/30 a0/20-family programs. Deltas each co-vary with a shape:
  bit 7 = f16 iteration (5 runs + q_sqrt_h), bit 31 clear = move form (`a1000090` follows, 6 runs), bits 10-11 = dot /
  two-lane iteration (4), bit 6 = with bits 10-11 (dotord, t_dot: 4), bit 13 = rsqrt with 2-word 0x1a (3), bit 14 = output
  in B / m16 (4). Every start field has at most 2 values: none reaches the 3-value bar, so none is encoded.
**Not done:** compiler/src/frame.rs. A general assembler would have to choose the start bits 6/10/11/13/14 and the write word
per shape, which is a template per shape (refused). sqrt/rsqrt, dFdx/dFdy/fwidth, LoadHalf, vertex min/max/compare stay
refused. Census unchanged (no code change).
**Own runs that would replace decoding with a fixed choice (one change each vs a passing run, not prepared):**
1. Our passing ALU program (ALU_START mul, k24 layout) with start bits 13 and 14 both set: if PASS, bits 13/14 are a
   capacity/temp field and we may always emit the larger value.
2. Same program with bits 10-11 set (and 6): if PASS, emit the dot/two-lane start for every ALU program.
3. Our passing move program (MOVE_TAIL) with the colour routed through one ALU copy so the tail becomes `800101dc` +
   `80126c6a`: if PASS, one tail for every program (drops the 0000029c form).

## 2026-12-18: Home Screen vertex `fixed_vert_lph_spc` from our compiler (iOS step a)

- The vertex function of the largest drawable Home Screen pipeline (queue 33, + `fixed_frag_lph_cph` blend, 18,189
  binds) compiles: constants 0:bool 0, 3:uchar 0, 46:bool 0, 53:uchar 1, 54:uchar 0; descriptor 0 Float4, 1 Float2,
  2 Float2, 3 Half4. IR = matrix (buffer 2) * position, uv * so.xy + so.zw (buffer 3), half4 colour moved.
- Checked offline (`vertex_e2e::ios_home_fixed_vert`, blob read from ~/idroid-m0/run1, skipped if absent): interpreter
  outputs equal those of the own replica vp_hm, and the words equal vp_hm's: full 60 words / 10 outputs, linked to the
  colour-only fragment 54 words / 8 outputs (= vendor HM1, TARGET4-NOTES 14). The catalogue simulator does not run
  P1 template words (`02a2ce0f ...` is not a catalogue form), so no word-level simulation.
- API for platform: `vertex::from_air(blob, entry, consts, formats, live)` (consts = (index, MTLDataType, bytes),
  formats = (location, MTLVertexFormat), live = `pair::live_varyings(frag)`), `vertex::air_func` for the IR + layout;
  `lower::specialize_with` for function constants. Unread varyings are dropped before the layout, so their attributes
  are not fetched (census.rs still builds the layout first; its accept/refuse is unchanged).
