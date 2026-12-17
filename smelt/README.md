# Smelt

Smelt is a direct Metal driver for iDroid on the Pixel 10 Pro (PowerVR DXT-48-1536). This folder holds its Rust code.
For now that is milestone M3 of `../METAL-DESIGN.md`, the kernel interface only. There is no Metal layer yet.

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
