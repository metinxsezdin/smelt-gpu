# Field solver: automatic decoding of encodings from existing captures (offline, 2026-12-18)

`pvr/tools/solver/` takes many (input variables -> vendor words) records and finds bit fields by search. It has no LLM
in the loop and it does not guess. Python 3 stdlib only. Run: `python3 pvr/tools/solver/crosscheck.py`. This runs the solver on
every record set, prints the field table and compares it with the hand-decoded fields. The full table, with offsets and
table values, goes to `$PVRSP/solver/fields.json`. Record caches are `$PVRSP/solver/{alu,tex}.json` (about 200 KB). The run
takes about 1.5 s; building the caches from the dumps the first time takes a few seconds.

## Method (core.py)
1. Constant bits. Noise bits are bits that differ between records whose variables are all equal (operands,
   allocations); they are excluded.
2. One-variable diff: for each pair of records that differs in exactly one variable X, the bits that flip are
   candidates for X (evidence `pair`). If there are 16 or more records, a bit that matches X on every record is also
   admitted (evidence `fit`). With about 560 hypotheses per bit, a chance match has p < 1%.
3. Bit slices. A bit is matched to bit s of t(X) when it equals that bit on every record. t is one of X, X+-1, X+-2,
   X>>1 or log2 X. This also finds fields whose bits are not next to each other.
4. The remaining bits that are a function of X are split into runs inside a 32-bit word. Each run is fitted as
   a*X + c (a = +-2^k). If that fails it is kept as a table.
5. A field is **decoded** only if:
   - it has 3 or more distinct field values,
   - the fit holds on every record,
   - no bit is also claimed by another variable,
   - for a table, at least 3 records repeat a value.
   Anything else is `partial` or unknown.
   In the ALU pools only, a leave-one-out pass runs: if dropping one record decodes 2 or more extra fields, that record
   is named in the output (`left out`). It is never dropped silently.

Inputs:
- `alu.py`: ALU batch 4 (`alu/out`, 150 programs). The op group is the last non-memory group whose (length, low byte)
  shape is not in `base`. The register variables come from `alu_ana.samples()`, that is, through the hand-decoded store
  data field (bits 25-27). The ALU results therefore depend on that field.
  - Integer forms (iadd, isub, iadd16) are pooled and cut to 64 bits: the 8-byte add is the first 8 bytes of the
    12-byte form (ISA-ALU-NOTES).
- `tex.py`: image entry (8 words) and sampler entry (4 words) through the descriptor pair at 0x8000020c00, using
  texstate.py loaders. The variables are the numeric CONFIG keys. The records are 102 captures from cap6, cap9,
  capst, captw, capmix3, capfbc and k03base.
  - Variables missing from some batches are skipped (lodbias).

## Cross-check against hand-decoded fields: 6 of 10 reproduced at the same positions
| set | field | hand | solver |
|---|---|---|---|
| ALU int (22 records) | dst | 19, 41, 53, 59 | decoded, same (fit) |
| ALU int | add a (lower register) | 15, 38, 37, 40 | decoded, same |
| ALU int | add b | 6, 16, 17, 36 | decoded, same |
| image | W-1 | 27-31 + 32-33 | decoded, same (pair) |
| image | H-1 | 42-47 | decoded, same (fit) |
| sampler | border/2 | 64, 65 | decoded, same (pair) |
| sampler | min / mip | 42 / 44 | partial: a 1-bit field has only 2 values (cannot meet the >= 3 rule; correct) |
| sampler | U / V address mode | 45-47 / 48-50 | partial: addru = addrv in all but 2 captures, so the solver keeps them apart and does not decode |

## New fields (decoded by the solver, not decoded by hand before)
| set | field | bits (value bit 0, 1, ...) | evidence |
|---|---|---|---|
| ALU conversions, 8-byte form (u2f, i2f, f2u, f2i; 12 records) | dst | 9, 10, 23 | pair, 7 values |
| same | source | 18, 22, 21 | pair, 7 values |
| ALU fmulk 4-byte form (7 records; fmulk_64_5 left out and named) | dst | 4, 16, 24 | pair, 6 values |
| ALU fmul 4-byte form (20 records) | dst | 4, 16, 24, bit 3 never seen | partial, fit: agrees with fmulk |
| ALU fadd 4-byte form (18 records) | dst bits 1, 2 | 16, 24 | fit; bit 4 is noise in that pool (fnadd/faadd differ) |
| image | texfmt code | 16-21 table (5 values) | fit; agrees with texstate SFMT codes at 16 |
These are not tested on held-out captures. A field counts only once a new batch predicts it.

## Still unknown or ambiguous
- Float sources (fmul/fadd hi/lo are partial), fma, imad, iaddk, imul, ineg, fneg, the 12-byte conversions: too few
  records per form, or no one-variable pairs.
- Sampler aniso, maxLod, magf, lodbias: 1-2 values only.

## Next capture (written, not run)
`nextjobs.py` writes `$PVRSP/solver/jobs.txt`: 10 cap6-syntax texture jobs. Each changes one variable from the cap6
base: addru 2/3, addrv 1/3, aniso 2/8, maxlod 1/2, lodbias -1/0.5. It also writes `$PVRSP/solver/alu_rows.json`: 24
alu_gen-shaped rows that move one operand at a time (fmul/fadd dst and sources, fma c, f2u dst).
