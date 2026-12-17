# smelt-shaderc: first half of Smelt's shader compiler

Metal AIR -> our small IR -> scalarise, constant folding, dead code -> linear-scan register allocation.
It stops where instruction selection for the PowerVR USC would start. It also has a table of the GPU operations
the IR needs, each with how much of it is known, and an encoder for the confirmed operations only.
Offline: nothing here talks to the phone.

## Dependency on metal2vulkan-air, and licence

- AIR reading (the metallib container, bitcode decode, typed IR, ABI metadata, canonicalization) comes from the
  `metal2vulkan-air` crate. It is used by **path dependency, not copied**. The path is set in one place,
  `Cargo.toml`, as `../../idroid-build/iDroid/work/src/metal2vulkan/crates/metal2vulkan-air`. Change it there only.
  Nothing in the iDroid tree is modified. Its own workspace supplies `edition`/`license` and `sha2 0.11`, which is
  already in the local cargo cache.
- The tests read metal2vulkan's fixture files in place. Their directory is the constant `M2V_FIXTURES` in
  `tests/shaders.rs`; `tools/census.sh` uses the same directory. No fixture or bitcode made from one is stored here.
- **Licence:** `metal2vulkan-air` is `GPL-2.0-or-later OR LGPL-3.0-or-later`. Any binary built from this crate links
  it, so for now the result is tied to that licence. The licence of our own code in this folder has **not been
  chosen yet**.

## Structure

| File | What |
|---|---|
| `src/ir.rs` | The IR: one straight-line SSA function. Types are bool, i32 and f32, scalar or 1-4 lanes. Inputs: vertex attribute, varying (by Metal's user key, flat or not), builtin. Buffer loads/stores at an i32 byte offset (uniforms are constant-space buffers). Outputs: position, varying, colour. |
| `src/lower.rs` | AIR -> IR. Uses `metal2vulkan_air::{container, decode, specialize}`, then walks the one block of the entry. Anything else is `Error::Unsupported("<construct>: `<AIR instruction>`")`: more than one basic block (branches, loops), textures and samplers, half/bfloat/i8/i16/i64 values, calls other than plain `air.convert` between i32 and f32, alloca, freeze, atomics, other parameter roles and stages. GEP offsets are computed from the types, never from the module's data layout. |
| `src/passes.rs` | `scalarise` (vectors -> one value per lane; extract/insert/shuffle disappear), `fold`, `dce`, `optimise` = all three. |
| `src/regalloc.rs` | Linear scan over a `RegFile { num_regs, reserved }`. A destination never shares a register with a source. No spilling: running out gives `Error::OutOfRegisters`, because the GPU's spill code is unknown. |
| `src/interp.rs` | Interpreter for the scalar IR. It runs in SSA form, or with an allocation applied (values live in a simulated register file, so a wrong allocation changes the result). |
| `src/backend.rs` | `GpuOp` and `PVR_OPS` (each op is decoded, partly or unknown, with the note it comes from), `needed_ops(func)`, the `Backend` trait, and the `Pvr` encoder. |
| `src/main.rs` | `smelt-shaderc FILE ENTRY [NUM_REGS]` prints the IR before and after the passes, the registers, and the needed GPU operations. FILE may be a metallib, a wrapped `.air` or raw bitcode. |
| `tests/shaders/*.ll` | Our own small test shaders: a vertex shader with a uniform struct, a fragment shader with a uniform and folding cases, and a kernel with integer ops. |
| `tools/census.sh` | Runs every metal2vulkan `.ll` fixture entry point through the compiler and prints the common refusals. |

### Constant folding: Metal's float rules
- f32 add/sub/mul are folded in f32, never through f64, with round to nearest even. This is IEEE, and Metal's
  default for these operations.
- Nothing is folded when an input or the result is subnormal, because whether the GPU flushes denormals is unknown.
  Nothing is folded when the result is NaN.
- `fdiv` is never folded: Metal allows 2.5 ulp for `/` without fast math, so a correctly rounded fold could differ
  from the GPU. `frem` and the math intrinsics are refused anyway.
- `fneg` is folded as a sign flip. There are no algebraic identities on floats (`x*0`, `x-x`, `x+0`), whatever the
  fast-math flags say.
- Integer division by zero, `INT_MIN / -1` and shifts of 32 or more are not folded. float -> int is folded only for
  in-range, non-NaN values. A `select` with a constant condition forwards the chosen operand.

### GPU operation table (from `pvr/ISA-NOTES.md` and `pvr/ISA-FRAG-NOTES.md`, 2026-12-17)
- **Decoded:** register `shl`, `and`, `mul`, `sub` (and reverse sub), only with result `t` and sources `t`/R1-R8
  (`mul` and `sub` first source: 3 bits, so R1-R7). `fcvt` R/G/B/A, which converts a float in shared register
  sh1-4 to an unorm8 pixel byte and assumes an RGBA8 target. The shared registers are filled by PDS DMA from a
  constant buffer; an `fcvt` that reads a computed value, as from a varying, is not known. The end groups.
- **Partly:** float add/mul (first source only; constants and the second source not settled), add/shr with a
  constant, integer constants (only inside those selectors), buffer load/store (count, words and stride decoded;
  registers and store source not), and the pixel write group G4.
- **Unknown:** vertex attribute read, position and varying write, varying read, builtins, float constants, fsub,
  fdiv, fneg, compare, select, conversions, or/xor, division.

The encoder copies the templates and bit lists from `pvr/tools/dis.py` and `asm.py`. Anything outside them is an
`Error::Encode`: another destination, R9 or above, a source wider than its field, or an op not marked decoded. No
instruction selection is done yet.

## What works (2026-12-17)
- The first pair, metal2vulkan's `vertex_varying_triangle` and `fragment_varying_color`, goes through all of the
  first half. Other shaders that go through: `fragment_constant_color`, `fragment_center_flat`, `kernel_invert_word`,
  two **Apple-compiled `.air` files** (`engine/ob3_vertex_input.air`, `engine/ob3_stage_input.air`), and our three
  shaders.
- Checked against values computed in Rust: these 10 shaders. `tools/census.sh` result: **243 of 2098** entry points in metal2vulkan's `.ll` fixtures are accepted, meaning lowering, the passes and allocation (32 registers) raise no error. Their values are not checked. 49 of the
  2098 are static initialisers, not shaders. The most common refusals are textures (394), branches (about 330),
  argument buffers (110), colour inputs (63), imageblocks (47) and half (43).
- What the first pair needs from the GPU (`needed_ops`):
  - vertex: VertexAttrRead (unknown), ConstFloat 0.0/1.0 (unknown), PositionWrite (unknown), VaryingWrite
    (unknown), End (decoded).
  - fragment: VaryingRead (unknown), ConstFloat 0.5/1.0 (unknown), ColorToUnorm8 (decoded), PixelWrite (partly),
    End (decoded).

## How to test

```
cd compiler
export PATH="$HOME/.rustup/toolchains/nightly-2026-11-03-aarch64-apple-darwin/bin:$PATH"   # cargo is not on PATH by default here
cargo test --offline        # 17 tests
cargo run --offline -- ../../idroid-build/iDroid/work/src/metal2vulkan/crates/metal2vulkan-validation/fixtures/public/engine/ob3_vertex_input.air ob3_vertex_input
tools/census.sh
```

- Needs the stable Rust toolchain (1.98 or later; 1.100 was used), the Xcode `clang` (it assembles `.ll` with
  `clang -c -emit-llvm -x ir`), and `python3` for the encoder tests.
- `xcrun metal` is not installed (no Metal Toolchain) and `llvm-as` is absent, so neither is used.
- The shader tests compare three runs of the interpreter against values computed directly in Rust: the
  unoptimised scalar IR, the optimised IR, and the optimised IR with registers allocated in a 24-register file with
  2 reserved.
- The encoder tests check every encoded group by running the notes' own disassembler, `pvr/tools/dis.py`, unmodified.
