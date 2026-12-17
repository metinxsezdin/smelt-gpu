# M0: what iOS asks of Metal (selector census), 2026-12-17

Goal (METAL-DESIGN.md section 7, M0): per-selector call counts, formats, pass shapes, pipelines and
shaders of SpringBoard + backboardd (+ one app) on the existing Vulkan host, to choose what
`PvrPlatform` implements first. Prepared offline on the Mac, with no phone and no downloads.

## 1. Result: the means already exist, so no new recorder and no new APK

reims-vgpu already has a **call recorder at exactly the `Platform` seam**:
`work/src/reims-vgpu/crates/reims-vgpu-vulkan/src/recorder.rs` (6k lines).

- It is switched on by the environment variable `REIMS_VGPU_RECORD=<dir>`, read once in
  `RtPlatform::new()` (`rt_platform.rs:294`). When the variable is unset, each hooked method costs
  one relaxed atomic load and a branch.
- **It is in the APK that was already built.** `strings build/apk/lib/arm64-v8a/libreims_vgpu.so`
  contains `REIMS_VGPU_RECORD`, `reims-vgpu.recorder`, `.m2vr` and the selector table. It is not
  behind any cargo feature or cfg.
- It records **one record for every `impl <Trait> for RtPlatform` method that core calls**. Each
  record carries Metal's selector (or an `m2v.*` name for the host's own plumbing), the receiver,
  and the arguments as values. Descriptors become maps:
  - texture descriptors: pixelFormat, width, height, usage, resourceOptions/storage, sampleCount;
  - pass descriptors: `m2v.setPass`, which includes tileWidth, imageblockSampleLength and
    threadgroupMemoryLength, and `m2v.setColorAttachment` / `setDepthAttachment` /
    `setStencilAttachment` with texture, resolve, load and store;
  - render pipeline descriptors: colours with blend state, depth/stencil formats, rasterSampleCount
    and vertexDescriptor with its attribute formats;
  - compute pipelines, sampler descriptors and depth/stencil descriptors.

  Every encoder command is its own selector, and `m2v.present` marks the end of each frame.
  The format is described in `work/src/metal2vulkan/docs/REPLAY-STREAM.md` sections 1-4, 8 and 9.
- **Shaders:** `newLibraryWithData:error:` refers to the metallib by its SHA-256. The bytes are
  written **once each** into `<dir>/blobs/<sha256hex>`.
- **Per-process degradation counts:** `<pid>.stats.txt` (every 5 s) carries `counted <code> <n>`
  for every `rt-unbuilt-*` / `rt-refused-*` kind.
- It is switched on at run time the way the project already does it: the app's
  `files/gpu-host.args` (`app/src/dev/idroid/panel/Gpu.java:174-179`, one argument per line, which
  replaces the default `-v`) together with gpu-host's `--env NAME=VALUE` (`gpu/host/gpu-host.cpp`,
  set before the library loads).

Other existing means that were checked. Each gives part of the picture, and none of them gives
the census:

- `REIMS_VGPU_TRACE` (`core/trace.rs`) is a timing timeline of about 14 event kinds, with no
  selectors.
- gpu-host `--trace-draws` gives one line per pass: attachment formats, load/store, fragment
  function names and draw counts. It is useful as a cross-check.
- `M2V_TRACE_PASSES=N` samples passes with formats and load/store, for timing.
- ikernel `--log frames` gives a per-process `gpu calls:` line: time in calls, the slowest
  selector, and the error count.
- The degradation counts line is printed in host.log.

The recorder was therefore chosen. Task 2 (a new worktree `iDroid-smelt`, branch `smelt-m0`) was
**not done**: no iDroid or reims-vgpu file was changed.

### Gaps of the existing recorder (stated, not fixed)

1. **No grouping by iOS process.** gpu-host is one process. The stream is named after the
   *host's* pid, and its object ids are the recorder's own, with no guest context. Workarounds,
   both in the procedure below:
   - (a) record one scenario at a time with frame windows (`--since-frame/--until-frame`);
   - (b) per-process totals come from ikernel `--log frames` (`gpu calls:` per process) and from
     host.log's `client N opened (pid comm)` lines.

   There is also one per-process view that already exists. gpu-host's `-v` writes a `calls:`
   line once a second for each client (`gpu-host.cpp` `note_call`). The line gives the
   accelerator calls by op/selector and `submits by type`, which counts the wire messages
   (RGFX_CMD numbers) that still come one per call. It does not count the rings' encoder
   commands. `m0_census.py --host-log gpu-host.log` sums these per client. Whether the client
   name is the iOS process name or ikernel's has not been checked: look at the
   `client N opened (pid comm)` lines.

   If the full split by process turns out to be needed, the smallest code change would be to add
   a guest-context argument to the recorder's `m2v.*` records, in a reims-vgpu worktree. That
   would need a new APK.
2. **Disk is bounded only by the procedure, not by code.** Segments are capped at 1 GiB
   (`SEGMENT = 1 << 30`), but the number of segments is not. The stream also holds `m2v.write`
   records: every changed 4 KiB of host memory that a command buffer can reach, which includes
   screen contents. The rate is **not measured**; my guess is hundreds of MB per minute of UI.
   Step 0 of the procedure measures it. The procedure then stops at a time limit and a `du`
   limit.
3. **Overhead when on is not low.** Each commit hashes reachable memory, so frame rate drops
   while recording. This is acceptable for a census, but this run is not a performance
   measurement.
4. **Shader features are approximated.** The analysis scans each metallib for `air.*` names.
   This is not a disassembly. The scan sets a milestone row only from names that mean the
   feature by themselves: `air.imageblock*` / `air.get_imageblock*` for M10, and `air.wg.barrier`
   for compute barriers.
   - **`[[color(n)]]` in-place reads cannot be seen this way.** `air.render_target` tags colour
     outputs and inputs alike (metal2vulkan-air `abi/mod.rs:727`), so that row always reads
     "not seen". The pass shapes (load `dontCare` with no store on extra colours) and
     metal2vulkan-air's reader on the blobs have to answer it.
   - Threadgroup memory (address space 3) is not visible as a string either.
5. Apple-private pixel formats (RGB10A8_2P_XR10, packed R10/RG10, YCbCr) print as `fmt<raw>`.
   Their raw values were not checked offline.

## 2. What was built and tested offline

- `cargo test --offline -p reims-vgpu-vulkan --lib recorder` (into the scratch target dir,
  1.7 GB). **32 passed, 15 failed, 1 ignored.** All 15 failures are `on_vulkan_*` tests that need
  a Vulkan loader. There is none on this Mac (`dlopen(libvulkan.dylib)` fails, which is
  environmental and not a code fault). No crate was modified.
- `command-replay dump/shapes` (metal2vulkan-validation) does **not** build offline: the
  `base64` crate needed by metal2vulkan-conformance is not in the local registry. The analysis
  script therefore reads the stream format itself, in Python, with no dependency.
- Analysis script tests: `python3 -m unittest smelt/tools/test_m0_census.py`, **10 passed of
  10**. They run on a synthetic stream written by the format's rules (no guest data). The cases
  are:
  - selector counts and receiver kinds;
  - texture formats, storage and samples;
  - pass shapes;
  - pipelines named `function@libhash` and ranked by binds, also across a frame window;
  - blend and vertex formats, and samplers;
  - frame windows and the sum over several streams;
  - a truncated tail record;
  - AIR names and the milestone table;
  - the host log's per-client lines.

  The encoding of the real recorder was checked against its source, but not against a real
  stream. `TextureDesc` is written as its `Debug` text with `Some(x)` read as `x`
  (`recorder/debug_value.rs:9`), so `resourceOptions`, `pixelFormat` and `usage` are plain
  uints. Attachment load/store are uints (`recorder/typed.rs:421`). Step 0 of the phone run is
  the first check on real data.
- APK: **not needed.** If one were wanted anyway, BUILD-NOTES.md records only `build-gpu.sh`
  taking 7 min. No total time for the full APK build is recorded. A full rebuild offline is not
  assured either: the Go modules and crates were downloaded once, and actool needs the noicon
  workaround.

## 3. Analysis script

`smelt/tools/m0_census.py DIR [--blobs DIR] [--out report.txt] [--json c.json]
[--since-frame N] [--until-frame N] [--top N]`

It prints, per stream and summed:

- Metal selectors ranked by count, with the host's `m2v.*` records listed apart;
- selector by receiver kind;
- pixel formats;
- textures (how made, format, size, usage, storage, samples; drawables are marked);
- render pass shapes, one per attachment as `slot:format/storage/load/store/xN` plus
  `+resolve`, and any imageblock, tile or threadgroup properties;
- render pipeline states (functions as `name@libhash`, colour formats and blend, depth, samples,
  vertex formats), and all pipelines **ranked by `set...PipelineState:` binds**;
- compute pipelines, vertex attribute formats, samplers, depth/stencil states and functions made;
- libraries by SHA-256 with their `air.*` names, and the `air.*` names ranked by how many
  libraries use them;
- **a feature table against the milestones (M4..M10)**: for each feature, used (count) or not
  seen;
- with `--host-log gpu-host.log`, the per-client `calls:` sums (section 1, gap 1).

Read the table as follows:

- A feature that is used belongs to its milestone.
- A selector that ranks high but has no milestone row is a missing item for METAL-DESIGN.
- A milestone feature that is never seen can be moved later.

The script prints names, counts and hashes only. It never copies blob bytes.

## 4. Phone run (the user, online, with adb)

Prerequisites: the installed `idroid-pixel10.apk` (debuggable, so `run-as` works) and a firmware
that boots to the Home Screen. Check free space first with `adb shell df -h /data` and keep at
least 6 GB free.

The iPhone device's home is `files/` itself (`Device.java:19`, subdirectory null), so
`gpu-host.args`, `gpu-host.log` and `ikernel.log` are in `files/`.

```sh
P=dev.idroid.panel
# 0. If files/gpu-host.args already exists, save its content first and put it back in step 3 instead of the rm.
adb shell run-as $P cat files/gpu-host.args
# 1. Switch on: the host's arguments for the next boot (keep -v, which the file replaces).
#    Written through stdin: adb joins its arguments, so quoting a sh -c across it breaks.
adb shell run-as $P mkdir -p files/m0
printf -- '-v\n--env\nREIMS_VGPU_RECORD=/data/user/0/dev.idroid.panel/files/m0\n' \
  | adb shell "run-as $P sh -c 'cat > files/gpu-host.args'"
# Optional: per-process call lines from ikernel (gpu calls:), if ikernel.args is in use, add
#   --log frames   to files/ikernel.args the same way (one argument per line).
adb shell run-as $P cat files/gpu-host.args
# 2. Start the app and boot iOS. Watch the size from a second terminal (stop at 4 GB):
while sleep 30; do adb shell run-as $P du -sm files/m0; done
```

**Step 0, a dry run (do this first).** Boot, wait 30 s at the Home Screen, then stop, pull and
analyse as in steps 3-6 below. Check two things:
- the census shows sensible formats and passes, which confirms the encoding on real data;
- `du` divided by the time gives the MB per minute.

Then set the time limits of the real run from that figure. Clear `files/m0` before the real run.

What to do in iOS. Note the wall-clock time of each step, so that frames can be matched later:

1. Boot to the Home Screen and leave it idle for 30 s. This covers SpringBoard and backboardd
   boot, wallpaper, icons and the dock.
2. Drag between Home Screen pages 5 times, then open and close one folder.
3. Pull down Control Center and close it. Pull down Notification Center and close it.
4. Open one simple app (Settings or Calculator), scroll for 10 s, and go back Home.

That is about 3-4 minutes in total. Stop earlier if `du` passes 4 GB.

```sh
# 3. Stop: SIGTERM the host first (gpu-host exits on it, and the last stats.txt is written),
#    then force-stop the app; the last ~50 ms of records may be cut, the script handles a cut
#    tail. Then switch off for the next boot.
adb shell "run-as $P sh -c 'kill \$(pidof libgpuhost.so)'"; sleep 2
adb shell am force-stop $P
adb shell run-as $P rm files/gpu-host.args
# 4. Pull (run-as cannot adb pull directly: tar through stdout).
mkdir -p ~/idroid-m0/run1 && cd ~/idroid-m0/run1
adb exec-out run-as $P tar -C files -cf - m0 blobs gpu-host.log ikernel.log | tar -xf -
# 5. Free the phone.
adb shell run-as $P rm -rf files/m0
# 6. Analyse on the Mac.
python3 ~/pixel10-powervr-driver/smelt/tools/m0_census.py m0 --host-log gpu-host.log \
  --out census.txt --json census.json
grep -h "client .* opened\|counted\|degradation" gpu-host.log m0/*.stats.txt | sort | uniq -c | sort -rn | head -50
```

The pull takes about as long as the data's size divided by adb's transfer rate. That rate was not
measured here; it is usually tens of MB/s over USB.
For windows, use `m2v.present` frame numbers: run the script with `--until-frame N` for "boot
only", and `--since-frame N` for the drag and the app. The `gpu-host.log` per-second lines give
the frame counts at each moment.

**Guest data:** `~/idroid-m0/` holds Apple's shaders (blobs) and screen contents (`m2v.write`).
Keep it outside every git repository and never push it. Only `census.txt`, with its names and
counts, may be quoted in notes.

## 5. Files

- `smelt/tools/m0_census.py`: the analysis script.
- `smelt/tools/test_m0_census.py`: its tests (synthetic stream, no guest data).
- `M0-NOTES.md`: this file.

## 6. Results of the recording (2026-12-17, done)

One boot, recorded from start: 1,314,954 calls, 3121 frames. Boot plus idle Home Screen = frames before 1245; then page
drags, a folder, Control Center, Notification Center (opened out of order, no effect on the sums) and Settings.
140 MB of stream, 55 MB of libraries (121 files, all match their SHA-256). Data in `~/idroid-m0/run1`, never in git.
Section 4's "reboot between dry run and real run" was not needed: the stream can be copied while iOS runs.
Procedure fixes: libraries go to `files/blobs`, beside `m0`, not inside it; an existing `gpu-host.args` must be kept
and extended, not replaced (it held `M2V_SHARED_COHERENT=0`; restored afterwards).

UI part (frames from 1245, 135,490 pipeline binds):
- **One shader pair dominates:** `fixed_vert_lph_spc` + `fixed_frag_lph_cph` (one library), with different colour formats, blend states
  and function constants. The four largest entries alone are 90,908 binds = 67 %. Vertex formats: float4, float2, float2, half4.
- Then path drawing (`path_*`), downsample / variable blur, glass background, luma boost, EDR scale, and the host's own
  present pass.
- **Pass shape:** colour 0 BGRA8 or RGBA16Float stored, plus a memoryless RGBA16Float colour 1, often a memoryless R32Float
  colour 2. Single-colour passes are only the host's present. Multiple colour attachments are needed from the start.
- **In-place attachment reads are used:** the host counted 48,261 `rt-attachment-in-place-reads` over the whole recording (6668
  by the first copy). The feature table says "not seen" because the script cannot see them (section 1, gap 4).
- Blend factors seen on the top pipelines: (1, 5, add) = one / one-minus-source-alpha, and (1, 1, add).
- Textures made: RGBA16Float 5374, BGRA8 3012, A8 300, fmt542 112, RGBA8 110, depth32f-stencil8 105, ASTC 4x4 40.
- Draws: 131,789 indexed, 29,712 not indexed. Compute in the UI part: 20 dispatches only; at boot about 2060 and some 8400
  compute pipelines made, so pipeline creation time matters.
- Not seen: argument buffers, imageblocks / tile dispatch. MSAA resolve: 6, all in the boot part.

Pass shapes counted per pass and per draw (UI part, frames from 1245: 18,912 render passes, 148,818 draws; script over
`m0_census.Census`, numbers only; colour 0 "?" = a texture not created in the stream, most likely the drawable, format
not recorded). "Pass rules" = `smelt-cmd` `passes.rs` (ATTACH-NOTES 7-8: tile layout, end-of-tile, clear and reload).
| Shape | Passes | Draws | Pass rules |
|---|---|---|---|
| A: BGRA8 stored + memoryless RGBA16F (clear 8115, dontCare 327, load 113) | 8,555 (45.2 %) | 14,434 (9.7 %) | built (4-word tile) |
| B: colour 0 BGRA8 (the drawable: 99.8 % of pipeline binds in these passes name c0 BGRA8Unorm, 0.2 % fmt554) (load) + memoryless RGBA16F + memoryless R32F | 4,402 (23.3 %) | 121,755 (81.8 %) | built (4-word tile, 32x32 proven only) |
| C: RGBA16F stored + memoryless RGBA16F (load 2188, clear 1340) | 3,528 (18.7 %) | 8,233 (5.5 %) | built (4-word tile) |
| D: RGBA16F + memoryless RGBA16F + memoryless R32F | 0 | 0 | built with the caller's wide program |
| single RGBA8 dontCare/store (host present) | 1,877 (9.9 %) | 2,449 (1.6 %) | single-target code (build.rs) |
| rest: memoryless RG32Float + BGRA8 + Depth32Float_Stencil8 (c0 BGRA8 or fmt542), fmt550 | 550 (2.9 %) | 1,947 (1.3 %) | refused (RG32Float, depth/stencil, fmt542/550 not measured) |
Biggest refused shape: BGRA8 load + memoryless RG32Float + memoryless BGRA8 + depth32f/stencil8 clear (280 passes, 426
draws); by draws the fmt542 clear variant (97 passes, 1,091 draws). Whole recording: 21,569 passes, 176,493 draws, same order.
Shape B pipelines: c0 BGRA8 + blend (1,5,add) 46.0k binds, no blend 43.3k, c2 R32F + blend (1,1,add) 10.6k (additive
blending into R32F: not captured yet). The fragment side is separate: tile reads into other registers and writes of computed values are still refused.

Consequences for the order of work (proposal): textures + sampler, blending, several colour attachments and in-place reads
before MSAA, mipmaps and most compute. First real target shader: the `fixed_*_lph` pair.

