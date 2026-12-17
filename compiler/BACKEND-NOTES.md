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
