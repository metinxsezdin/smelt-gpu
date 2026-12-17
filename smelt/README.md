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
    src/desc.rs               Desc (size, clear, draw), Layout (GPU addresses, vendor placement per size), Programs
    src/build.rs              builders: context data, TA, 3D, TDM + stream, constants, VDM, FBC entry, state record,
                              texture state sizes, PDS data address patches, USC size bits; UNKNOWN_* constants
    src/snap.rs               tri.cmd/tri_va.bin and fulllog_gfx capture readers (capmap.py port), apply, compare
    examples/draw.rs          clear + N triangles at 32 or 64 with the built commands (--dry: packets only)
    examples/coverage.rs      per block: non-zero words understood / UNKNOWN_* / from the input
    tests/blocks.rs           built blocks against sz32, sz64 and the captures in tri/ (fits and held-out)
    tests/draw_tri.rs         draw at 32x32 defaults == tri: packets, command bytes, buffer contents
    tests/tags.rs             no unnamed non-zero word; 32 -> 64 changes exactly the 49 known words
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
viewport words, clear word), the FBC table entry, the state record, the size words of the texture states, the address
words at the start of the caller's PDS data blocks and a size field in two USC words. Input is a `Desc`: size, clear
word, one draw (`vertices` = 3 x triangles, three corners, colour), a `Layout` and the caller's `Programs`.

- Every written word has a name and a `Kind`: **measured** (seen in captures), **fit** (formula from 32 and 64 only),
  **guess**, **partial** (a named field sharing its word with `UNKNOWN_*` bits), **unknown** (a named `UNKNOWN_*`
  constant with its offset) or **input** (program offsets, and the 48 undecoded words of the geometry context data,
  which come from the caller's `tri.cmd`). A test checks that no non-zero word is unnamed.
- Code (USC, PDS), whole buffers and context words that are not understood are never in the source. They are read at
  run time from the `tri.cmd` + `tri_va.bin` of the size (`pvr/tools/mktri.py`, `mksize.py` for 64x64) and the
  builders write over them.
- Limits (refused, not guessed): sizes other than 32x32 and 64x64 (unless `force`), more than one draw, vertex counts
  that are not a multiple of 3. N triangles are one draw: the vendor shader places triangle t in band t of N, so the
  triangles are not independent. Depth, clear-only and vertex buffers are outside the model.

Coverage of the 32x32 baseline (`cargo run --offline -p smelt-cmd --example coverage -- --dir DIR`), 239 non-zero
words: 91 understood (55 measured, 29 fit, 7 guess), 8 partial, 77 `UNKNOWN_*`, 63 from the input (48 of them
geometry context words). Per block understood / non-zero: TA 10/21, 3D 19/40, TDM 4/9, constants 19/36, VDM 9/31,
context data 5/53, FBC entry 1/2, state record 2/4, TDM stream 6/17, texture states 4/14, PDS address slots 12/12.
Plus bits 4-7 of two USC words (fit).

Checks (`tests/blocks.rs`, `SMELT_CMD_DATA` = folder with `sz32/`, `sz64/`, `tri/`). TA +0xa0 (run-time sync address)
is excluded. "Field words" = non-zero words of named fields and `UNKNOWN_*` constants:

| Case | Kind | Result |
|---|---|---|
| sz32 (= rawtri input), r02 (32), r07 (64), r06 (green), r08 (7 triangles) | fit: the fields came from these | 177 (179 at 64) of 177 field words right in each |
| sz64 (mksize.py output) | fit: agreement with the Python fit only | 179 / 179 |
| r11 (64x64, full-target triangle) | held out: the words that differ from r07 | 6 / 6 (the positions) |
| r04 (repeat of the baseline) | noise control | 0 words differ from r02 |
| r09 (vertex buffer) | outside the model | 518 / 537 equal; the 19 others are the vertex-fetch words of GFX-NOTES and 5 PDS address slots |
| r10 (depth), r05 (clear only) | outside the model | 46 and 98 words differ (allocations move / no draw); reported only |

`tests/tags.rs` (no data): 32 -> 64 changes exactly the 49 words TARGET-NOTES lists. `tests/draw_tri.rs`: `draw` at
32x32 defaults equals `tri` (330 packets with handles, the 5 command blobs, 35 buffers at the kick and at unmap);
the pixel rule gives captri's covered/edge counts (112/32, 480/64, 40/224 for 7 triangles).

```sh
SMELT_CMD_DATA=/path/to/scratchpad SMELT_TRI_DATA=/path/to/sz32 cargo test --offline -- --nocapture
cargo build --offline --release --target aarch64-linux-android -p smelt-cmd --example draw
```

On the phone (only with iOS shut down), from a folder with the `tri.cmd` and `tri_va.bin` of that size:

```sh
./draw                          # 32x32, one red triangle: the same packets and buffers as ./tri
./draw --tris 3 --colour FF00FF00
./draw --size 64 --dir sz64     # needs mksize.py output; other sizes only with --force
./draw --dry                    # no driver: PKT lines
```

`draw` prints `BUILT n words written, m differ from the input`, then checks every pixel that is not on a triangle
edge (captri's rule) and prints `RESULT PASS|FAIL` and `DONE` / `DONE, WRONG PICTURE`. It keeps smelt-kmd's rules:
poisoning after a failed call or an unsignalled fence, clean-up in rawtri's order. A bad input or description stops
it before the first bridge call.
