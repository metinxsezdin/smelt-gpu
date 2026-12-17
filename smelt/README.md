# Smelt

Smelt is a direct Metal driver for iDroid on the Pixel 10 Pro (PowerVR DXT-48-1536). This folder holds its Rust code.
For now that is milestone M3 of `../METAL-DESIGN.md`: the kernel interface (`smelt-kmd`) and the render commands
(`smelt-cmd`). There is no Metal layer yet.

Licence: **not chosen yet** (still open, see METAL-DESIGN.md §6).

## Structure

```
smelt/
  Cargo.toml                  workspace
  .cargo/config.toml          NDK 29 clang as the linker for aarch64-linux-android
  smelt-kmd/                  pvrsrvkm bridge interface, DDK 26.1.6967606 only, std only, no crates
    src/abi.rs                packed bridge structs (compile-time size checks), call ids, ioctl numbers, packet masks
    src/transport.rs          trait Transport; Ioctl (render node, raw syscalls) and Recorder (no driver)
    src/lib.rs                Device: DRM version + CONNECT (BVNC) + alignment check; call checking; poisoning
    src/mem.rs                MemContext, heaps, GPU address allocator per heap, Buffer (PMR, map, CPU map), BufferSet
    src/gpu.rs                SyncBlock, Timeline, Fence, Render/Transfer/ComputeContext, FreeList, HwrtSet, the 3 kicks
    examples/tri.rs           the render of ../pvr/rawtri.c (--dry: packets only)
    tests/tri_packets.rs      the tri packets must equal `rawtri --dry --kick` (C built with cc at test time)
    tests/kmd.rs              allocator, clean-up order, nothing freed after an unsignalled fence
  smelt-cmd/                  render commands built from named fields; std only; lib does not depend on smelt-kmd
    src/lib.rs                Block (words + source of each word), Kind (measured/fit/guess/unknown/input), coverage
    src/desc.rs               Target (width, height, optimal/linear, rgba8/bgra8), Desc, Layout (vendor placement per
                              target), Programs, USC tables; refusals of unmeasured values
    src/build.rs              builders: context data, TA, 3D, TDM + stream, constants, VDM, FBC entry (optimal only),
                              state record, image states, PDS data address patches, USC words; UNKNOWN_* constants
    src/snap.rs               tri.cmd/tri_va.bin, va dump and fulllog_gfx capture readers (capmap.py port),
                              relocation to a target's layout (mksize.py port), apply, compare
    examples/draw.rs          clear + N triangles into any measured target, from the 32x32 input (--dry: packets only)
    examples/coverage.rs      per block: non-zero words understood / UNKNOWN_* / from the input
    tests/blocks.rs           built blocks against sz32, sz64 and the captures in tri/ (fits and held-out)
    tests/targets.rs          prepared input against the 16 target runs cap2/size s01..s16 (fit, held out, checks)
    tests/draw_tri.rs         draw at 32x32 defaults == tri; 32 and 64 == the version that ran on the phone; run list dry
    tests/tags.rs             no unnamed non-zero word; 32 -> 64 changes exactly the 49 known words; refusals
```

Rules the code keeps:
- It refuses any kernel driver other than 26.1.6967606 with BVNC 0x470002099004bc.
- Objects free themselves on drop, children first. Lifetimes enforce the order.
- After a failed bridge call, or a fence that did not signal, the device is *poisoned*. From then on no bridge call
  is sent, and drops only unmap and close fds. Closing the render node lets the kernel release the rest, as the
  C programs do. `Device::close` returns the first error.
- Errors are typed (`smelt_kmd::Error`) and nothing panics.

## Build and test

Use the toolchain that has the Android target. Run everything offline:

```sh
export PATH=$HOME/.rustup/toolchains/nightly-2026-11-03-aarch64-apple-darwin/bin:$PATH
cd smelt
cargo build --offline
cargo test --offline
SMELT_TRI_DATA=/path/to/folder/with/tri.cmd+tri_va.bin cargo test --offline -- --nocapture   # packet comparison
cargo build --offline --release --target aarch64-linux-android --example tri
```

- Without `SMELT_TRI_DATA`, the packet test skips and passes. Its SKIP message shows only with `--nocapture`.
- `tri.cmd` and `tri_va.bin` come from `pvr/tools/mktri.py`. They are vendor data: never put them in the repository.
- The test needs `cc`.
- When comparing packets, user pointers, kernel handles, the pid and timeline fds are masked as "nonzero". Null
  pointers must still match.

On the phone (only with iOS shut down), from a folder with `tri.cmd` and `tri_va.bin`:

```sh
./tri                 # render + copy + check of every pixel; prints DONE or DONE, WRONG PICTURE
./tri FF00FF00 4      # another colour (ABGR) and a shift of 4 pixels to the right
./tri --dry           # no driver: prints the PKT lines
```

## smelt-cmd: commands from named fields

`smelt-cmd` builds what `tri` replays: the TA (176 bytes) and 3D (584) commands, the context data, the 137.4 copy command
and its stream, the VDM control stream, the constants block (push constants, shader literals, draw record, tile and
viewport words, clear word), the FBC table entry, the state record, the image states (colour target, copy source,
SPM), the address words at the start of the caller's PDS data blocks and seven USC words. Input is a `Desc`: a
`Target` (width, height, `Tiling::Optimal | Linear`, `Format::Rgba8 | Bgra8`), clear word, one draw (`vertices` =
3 x triangles, three corners, colour), a `Layout` and the caller's `Programs`.

- Every written word has a name and a `Kind`: **measured** (seen in captures), **fit** (a formula fitted to them),
  **guess**, **partial** (a named field sharing its word with `UNKNOWN_*` bits), **unknown** (a named `UNKNOWN_*`
  constant with its offset) or **input** (program offsets, and the 48 undecoded words of the geometry context data,
  which come from the caller's `tri.cmd`). A test checks that no non-zero word is unnamed.
- Code (USC, PDS), whole buffers and context words that are not understood are never in the source. They are read at
  run time from rawtri's 32x32 `tri.cmd` + `tri_va.bin` (`pvr/tools/mktri.py`); `Snapshot::relocate` moves them to the
  target's layout (as `mksize.py`) and the builders write over them. Exception: the seven USC words are whole
  32-bit words copied from captures (tables in `desc.rs`).
- Rules: `pvr/TARGET-NOTES.md` section 6. Optimal targets round to 8 (+0x68, floats) and 16 (3D +0x100 = H16-1,
  +0x104 = W16-1) and pad the image to powers of two; linear targets use the exact size everywhere, row pitch W*4,
  the image address and stride in the colour target's image state 0xf040011000, and no FBC table (not built, buffer
  dropped, `DEVMEMINVALIDATEFBSCTABLE` not called, as the vendor). Corrected from the first version: 3D +0x100/+0x104
  are H/W, constants +0x130.. are W, W, H, H, TDM stream +0x8c is H-1 and +0x90 W-1, +0xf8 holds clog2(W), clog2(H).
- Refused unless `force` (then the nearest measured value is used, marked guess): tile counts (32x32 tiles) other
  than 1, 2, 4, 8, 16, 64 (USC words); linear sizes other than 32x32 and 100x36 (USC +0xc); optimal targets past
  128 other than 256x256 (FBC entry nibble). Always refused: sizes 0 or past 4096, more than one draw, vertex counts
  that are not a multiple of 3. Not modelled: optimal without FBC (vendor storage/mutable images), depth, vertex
  buffers. N triangles are one draw: the vendor shader places triangle t in band t of N.

Checks (vendor data, never in the repository; skipped without the variables). TA +0xa0 (run-time sync address) is
never compared.

| Test | Data | Result |
|---|---|---|
| `blocks.rs`: field words of the blocks | `sz32`, `sz64`, `lin32`, `tri/` r02..r11 | all fit cases 181-183 / 181-183; r11 held out 6 / 6; r04 noise 0 |
| `targets.rs`: whole prepared input vs vendor, fit | s01 s02 s04 s05 s07 s08 | every word right (e.g. s05 100x36: 52 / 52 changed words, 312615 / 312615 in all) |
| same, held out with `fit_only` | s03 128, s06 256, s12 linear bgra8 | 124 / 133 changed words; the 9 misses are the table items (USC words for 16 and 64 tiles, FBC nibble 4) |
| same, full rules, partly fitted and checks | s03 s06 s12 s13, s09, s14 (va, 30 buffers), s15 (va, 31 buffers), s16 | every word right |
| `draw_tri.rs`: `draw` at 32x32 == `tri` | `sz32` | 330 packets, 5 command blobs, 35 buffers equal |
| `draw_tri.rs`: 32 and 64 == the phone version (fdf7d46; 64 then from mksize output) | `sz32` + golden files | byte-identical packets, commands and buffers |

```sh
SMELT_CMD_DATA=/path/to/scratchpad SMELT_TRI_DATA=/path/to/sz32 SMELT_DRAW_GOLDEN=/path/to/golden \
  cargo test --offline -- --nocapture
cargo clippy --offline --all-targets -- -D warnings
cargo build --offline --release --target aarch64-linux-android -p smelt-cmd --example draw
```

`draw` prints `TARGET` (size, layout), `BUILT n words written, m differ from the input`, then checks every pixel that
is not on a triangle edge (captri's rule; BGRA8 expects R and B swapped): `RESULT-COPY` for the vendor-style 137.4
copy, and for linear targets also `RESULT-DIRECT` for the image memory read straight after the render fence, and a
`VERDICT` line that tells the two apart. `DONE` only if all pass, else `DONE, WRONG PICTURE`.
Image memory: rawtri and smelt-kmd map every CPU-visible buffer with `mmap(MAP_SHARED)` of the render node at
PMR << 12; the cache mode is in the alloc flags (`pvrsrv_memallocflags.h`: GPU bits 8-10, CPU bits 11-13). Our
optimal image is 0x333 (GPU cache-incoherent, CPU uncached write-combined). A linear image is allocated 0x33, the
flags of the vendor's host-visible linear image (s09) and of our readback buffer: GPU and CPU uncached
write-combined. So no cache maintenance is needed or done (none appears in any capture either); the CPU reads after
the fence and a memory barrier.

### Phone run list (only with iOS shut down; `sz32/` = rawtri's 32x32 tri.cmd + tri_va.bin; stop at the first failure)

| # | Command | New risk | A failure means |
|---|---|---|---|
| 1 | `./draw --dir sz32 --linear --keeplayout` | the 13 linear words, no FBC buffer or FBSC call, image flags 0x33; addresses of the proven 32x32 run | COPY+DIRECT fail, 0 words changed: linear target state / USC words wrong, or the target is not taken from state 0xf040011000. Sheared rows: stride field. DIRECT fail only: mapping (0x33) or pitch. COPY fail only: copy source state for linear |
| 2 | `./draw --dir sz32 --linear` | vendor linear layout (image 0x1000, everything after it 0x1000 lower) | relocation for linear (SPM, readback, constants, TDM stream moved down) |
| 3 | `./draw --dir sz32 --linear --bgra8` | BGRA8 bits (target state +0 bit 13, +0x10, 3D +0xf8 bit 11) | '?' pixels with R/B unswapped: format bits ignored or applied twice |
| 4 | `./draw --dir sz32 --bgra8` | BGRA8 with FBC (FBC format word bit 18 cleared) | the FBC entry's format word; a pass of 3 with a fail here isolates it |
| 5 | `./draw --dir sz32 --width 64 --height 32` | first non-square target (W/H order of every size word) | mirrored or cut picture: a W/H swap in 3D +0x100/+0x104, constants or TDM stream |
| 6 | `./draw --dir sz32 --width 100 --height 36` | non-power-of-two: rounding to 8/16, padded image, 8 tiles | missing right columns or bottom rows: W8/W16/Wp rounding or tile words |
| 7 | `./draw --dir sz32 --size 128` | 16 tiles: USC words of another form (table from s03) | blank or partial tiles: the 16-tile USC words |
| 8 | `./draw --dir sz32 --size 256` | 64 tiles, FBC nibble 4, an extra page before the TDM stream (one capture) | the 64-tile USC words or the FBC entry nibble |

Optional after 6 passes: `./draw --dir sz32 --linear --width 100 --height 36` (linear USC +0xc of s13, pitch 400).
Regression (already proven): `./draw --dir sz32` and `./draw --dir sz32 --size 64` send byte for byte what ran before.
