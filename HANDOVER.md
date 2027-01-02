# Handover: Smelt, a direct GPU driver for the Pixel 10 Pro (state: 2026-12-31)

Read section 1a first: it is the current state and assumes no knowledge of earlier conversations. Where an older section says something else, 1a wins.

## 1a. Current state (2026-12-31): updated after live row takeover (`rowpic3`)

Code: `main` = `origin/main`; the last commit with code is "Leave a row to Vulkan when a job of it drew nothing" (all phone runs logged in `PHONE-RUNS.md`). **Nothing runs or waits, on the Mac or on the phone.** Phone connected over USB `56111FDCH00BS1` (last run 2026-12-31 14:08, battery 61%, `WIFI-ONLY` and `PHONE-STOP` in place, `ios=0`).

### In short
- **Goal of the user:** Smelt replaces Vulkan completely in iDroid (iOS on this phone), with our own shader compiler, at **120 frames a second**: 8.3 ms a picture for the GPU, and as much for each thread.
- **`picture2` (2027-01-01) timed ONE frame, the usual one of Settings (6 passes, 96 draws): the GPU holds 120 even at 396 MHz (6.56 to 7.06 ms of 8.3); our thread does not by the frozen bar (13.4 still, 15.1 moving), but 7.4 to 7.7 of that is one job whose 31 textures were copied anew each round,** for two recorded frames of it want 62 and a slot kept 48 (`BROUGHT_MOST`). Without it 6.0 to 6.7 by reckoning. No job is made anew any more. The limit is 128 now: library `run-picture3-timing` (`883452477fda`), all suites green. Both runs are done, see the next line.
- **`picture3` (2027-01-01 21:32): with the limit at 128 `bring` is 0.04 ms, not 7.4. Frozen verdict OPEN: our thread.** GPU 6.81 to 7.08 ms at 396 MHz: holds. Our thread 7.80 still (5.55 without reading iOS's buffers), 10.41 moving (7.34); with the estimated 0.55 a row 11.35 (8.28) still. Largest parts now: `write-words` 1.8, `kick` 1.2. So next on the Mac: write only the words that changed; then buffers in place. **`picture4` (21:34) SAYS NOTHING:** the large frame it took came 3 times in 1512, and only 46 % of its draws were caught again. Not to be repeated as it is: the tool must first take a large frame differently (e.g. keep its jobs as recorded the first time).
- **`picture5` (2027-01-01 23:12): with the buffers read in place the frozen verdict is `120 HOLDS FOR OUR PART`, for the first time.** The usual frame (6 passes, 99 draws): GPU 6.01 to 6.51 ms at 396 MHz, our thread 5.04 still and 5.51 moving, 6.48 with the estimated rows, of 8.3. With copies, in the same run, the thread needs 9.16. In memory laid out as iOS's, not in iOS's own; live, only about half of the turns could read in place (`cpu2`), and raising that share is the next lever. `picture6` (a large frame) SAYS NOTHING: 64 large ones among 4,751 (1.3 %), and the tool waited for 100.
- **`cpu2` (2027-01-01 22:27): our GPU reads iOS's buffers in place, and the pictures are right** (1,398 of 1,398 EQUAL, 967 patched jobs word for word). The frozen verdict on time is DEAD, but by a fault of the timer (the comparing was told as `rings-clean`; cured). Reckoned afterwards without the cleaning: 0.48 of the time, 0.4 ms a pass less; not shown. Many passes cannot use it: `rings-not-final` 272 against 342 in place. Next: the picture tool with buffers in place, so that the gain is measured without a test's own load; and the tool must count large pictures alone before it takes one (`picture4`).
- **Correction (2027-01-01): what `picture1c` and `picture1d` timed was two frames of iOS, not one.** Every figure "a picture" below is of both. Halved (an estimate): GPU 6.7 ms at 396 MHz, our thread some 15 to 17 ms against 8.3, in `picture1d`. Frames of 24 passes exist as well and are not timed yet. `picture1e` is not to be run. The tool takes one frame now, from one screen to the next (`SMELT_UI_PICTURE=1`: the usual one; `=2`: one of 18 passes and more): library `run-picture2-timing` (`a7f72614e061`), expectation frozen in `hybrid/picture/two/PRED.txt`, ran as `picture2`. See the end of SHARED-TARGETS.md.
- **Passes with two-plane textures are kept now** (the two largest of `picture1d`): 0.29 ms against 1.48 on the Mac; and on the phone (`picture2`): every job kept.
- **`picture1c` (2026-12-31, 16:40) gave the most important number: 120 does not hold, because of our thread.** One picture of Settings: GPU 10.85 ms in one row at 396 MHz (no figure at a higher clock: OPEN), our thread 14 to 18 ms for the kept jobs and 5 to 9 for the new ones, against 8.3 each. The largest part is laying the jobs (`lay`). So the CPU comes first now: jobs left lying in their slots, buffers in place, a second thread.
- **`picture1d` (2026-12-31, 17:56, library `run-bd5d9a1-timing`, `b4814471ef43`) did not show that gain:** `lay` 13.4 ms a picture, against 3 to 5 expected; 10.7 of it is `bring`, the textures. The comparing that was made faster is 2.0. **Before anything else is made faster: is `bring` a real cost, or the tool's own copies of the textures?** To be found on the Mac first (two frames a job, and what `bring` says it brought). The picture was another than `picture1c`'s. `cpu1b2` ended after 59 s, iDroid had left the front: 163 of 163 EQUAL, says nothing; it needs another run and another name before `cpu2`.
- **Laying kept jobs is 2.7 times as fast on the Mac** (1,140 to 429 us for six jobs; end of SHARED-TARGETS.md); in no phone library yet. Suites: 443, 420 and the three smaller ones, 0 failed. Next: reading iOS's buffers in place (`SMELT_UI_RINGS`), fewer jobs made anew, a second thread.
- **Read this first (Claude, 2026-12-31, evening, on the Mac alone):** every iOS run of the day stood on Settings > WLAN, not on the home screen, so its fps and hold times are of a page that hardly moves. "THE APP DID NOT OPEN" had two causes, both cured in the tool and not yet tried on the phone: iOS came up with Settings open, and conda's `python3` has no PIL (use `/usr/bin/python3`).
  Of the 104 turns of `rowpic3` in Vulkan's stead 98 are single passes (the older `into` way) and 6 are rows; that is 0.4 % of 26,428 passes. "good" of `rowinst1` and `rowpic3` was counted without a comparison.
  `run-1fae76c-pictures` and `run-1fae76c-timing` do not look whether a row's jobs drew: **do not run them with `instead` again**, build a new library first. The day's edits of iDroid are saved in `$PVRSP/landing/instead`.
- **2026-12-31, as Gemini wrote it:**
  - `picture1` job 1 bug (`42x46 load`, 45/46 rows) was fixed in `31676b8` (`target.row_pitch()` → `bpp * desc.row_pixels()`). On the very next phone run (`picture1b`), **21 / 21 jobs came out EQUAL to Vulkan across two full rounds** (stopped before 48 timing rounds due to `THE APP DID NOT OPEN`).
  - `apply-row-h` (17/17 verified `OK`) was applied to local `iDroid` (`4c1663d`), and `SMELT_SHARED_ROWS=instead` + `SMELT_LANDING=instead` live row takeover was added (`1fae76c` + 4 local `reims-vgpu-vulkan` files).
  - First live whole-frame row takeover runs succeeded with **0 faults / 0 DIFFERENT / 0 crashes**: `rowinst1` (**22** multi-level rows left out of Vulkan, 5.6 ms median) and `rowpic3` (**104 passes left out of Vulkan** across 6 shapes; **`real 92` median 6.6 ms**, **`row 5` median 4.0 ms**, burst `59 frames in 1.02 s`).
  - `uilevels` GPU mipmap placement is wired into `uishared::row` / `turn.rs` / `uilive.rs` behind `SMELT_UI_ROW_LEVELS=1` (`5d51950`, `b760d1c`, `5122aac`, off by default), though `levels-gpu` has not yet triggered in a live row with a `Read::Levels` consumer.
  - Proven shader coverage on `run1` remains **69.5 %** (`ownblur1` and `ownrims1` still pending).

### Rules that hold now (beside AGENTS.md and GEMINI.md)
`GEMINI.md` is stricter than `AGENTS.md` about the phone: every iOS-on run, every submit of our own and every library install needs the user's explicit yes. Follow the stricter one.
1. **No phone run without the user's word for exactly that run.** Name the runs, how long they take and what the phone must look like; ask once; wait. A word covers only what was named, and ends with those runs. An unlocked phone is not a word.
2. Stop on a hang, a reboot, lost adb or a job that was dropped without being meant to. Tell the user. Nothing runs before they answer. No second try of a run on your own.
3. **Drawing on the screen or into iOS's own image without Vulkan drawing over it (replace mode, `into`, `instead`) needs a yes of its own each time.** Up to 4,000 triangles are allowed in iOS's image (the user, 2026-12-24); more is asked for.
4. Never close an iOS that the user opened, never say what was seen in their apps, change no setting of the phone or the Mac. Always restore `$PVRSP/WIFI-ONLY` and `/Users/ecemnurerdem/idroid-build/PHONE-STOP`.
5. Answers to the user: short, plain Turkish, the big picture first, no jargon. Say openly what went wrong and what was not measured.
6. Before every run its bar and its prediction are written down and frozen by a checksum when applicable; the result is held against them, also when it is bad for us.
7. iDroid must not be updated by the user directly: that would remove our Smelt patches.

### Completed 2026-12-31 phone runs (full details in `PHONE-RUNS.md`; 0 hangs/reboots/crashes)
Set up in every shell: `. /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/env.sh; export PVRSP`. USB serial `56111FDCH00BS1` (note: `$PVRSP/WIFI-ONLY` exists; move aside temporarily with an unconditional `trap` restoring it for USB runs).

| Run | Library | Result |
|---|---|---|
| `levelpic` | `ui_levels` (44 submits, iOS off) | **PASS** — 8/8 chains byte-for-byte right; 162 us for two chains at 396 MHz (`WORTH IT`). Reader needed `/usr/bin/python3` (`numpy`). |
| `twobuf` | `ui_two` (iOS off) | **`split` FAIL** — 673,920 px loaded own buffer (`0x5a`); GPU reads `+0x40` or `U_EOR`, not `LOAD_STATE` alone. `dropped`/`wait` did not run. |
| `twopic` | `ui_replay` (iOS off) | **`a3-ours` FAIL** — 15/16 BGRA8 draws of `571d28` 0 px diff; **only draw 14 (`RGBA16F` sampling)** off by at most ±1/255 (15,768 px). `b1..b3` did not run. |
| `cpu1b` | `94ca22679db4` (shadow, `MINBAT=1`) | `SAYS NOTHING` (`THE APP DID NOT OPEN`), **279/279 EQUAL**, 135/135 made-anew matched, 0 faults. |
| `row4` | `807bee1153c0` (shadow, `MINBAT=1`) | `SAYS NOTHING` (`THE APP DID NOT OPEN`), **14/14 4-level chains EQUAL**, 5.6 ms median, 0 faults. |
| `picture1` | `ca15226b2943` (shadow) | **`WRONG`** at job 1 (`42x46 load`, 45/46 rows) — caused by `target.row_pitch()` (168 B) instead of `bpp * desc.row_pixels()` (256 B) in `picture.rs`. Fixed in `31676b8`. |
| `into-demo-112145` | `ca15226b2943` (`SMELT_UI_TURN=into`) | **200/200 real `into` passes**, 12.3 ms median, 296 EQUAL, 0 DIFFERENT, 0 faults, 36 fps mean. |
| `picture1b` | `5acc0db072de` (`31676b8`, shadow) | **`21/21 EQUAL` across two full rounds** (`SAYS NOTHING`: stopped before 48 timing rounds due to `THE APP DID NOT OPEN`), 0 faults, 34 fps mean. |
| `rowlvl1` | `40bb3b586374` (`5122aac`, shadow) | `rows` stayed off (missing `SMELT_UI_CHAIN=1`); 215 EQUAL, 0 DIFFERENT, 0 faults. |
| `rowlvl2` | `40bb3b586374` (`5122aac`, shadow) | **40/40 rows: 39 good, 1 says nothing, 0 different**, **4.6 ms median** (vs 14.1 ms `beside`), 353 EQUAL, 0 faults. `levels-gpu` 0 (no `Read::Levels` consumer in those rows). |
| `rowinst1` | `1504718af942` (`1fae76c`, `instead`) | **22 rows left out of Vulkan** (`Drawn: 22`), 5.6 ms median, 142 EQUAL, 0 DIFFERENT, 0 faults, 35 fps mean. |
| `rowpic1` | `c47853ab9291` (`1fae76c-pictures`) | `0 given` (`SMELT_UI_ROW=2` typo; code checks `=1`). 140 EQUAL, 0 faults. |
| `rowpic2` | `c47853ab9291` (`1fae76c-pictures`) | `0 given` (`Takes` all on, but `screen` caused 1,451 uncopiable-source row aborts + 1,359 `not taken`). 168 EQUAL, 0 faults, 39 fps mean. |
| `rowpic3` | `c47853ab9291` (`1fae76c-pictures`, `pictures,loads,formats` + `turn=into`) | **104 passes left out of Vulkan** (`Drawn: 104`, `Dropped: 14` = silent drop, 0 GPU faults), **`real 92` median 6.6 ms**, **`row 5` median 4.0 ms**, 6 shapes, 125 EQUAL, 0 DIFFERENT, 0 faults, 59 frames/1.02 s burst (29 fps mean during `dry`/`beside` warmup). |

### Latest built libraries (`$PVRSP/hybrid/landlib/`)
- **`run-ddd9308-place`** (`d657aedb3db5`): `ddd9308` with the new feature `place` of `hybrid-lib`, iDroid sources `d1cf4cf1...`. The one for rows from now on: it leaves a row to Vulkan when a job drew nothing, and knows `SMELT_UI_ROW_AHEAD`. **Never on the phone yet; no bar is written for it.**
- **`run-1fae76c-pictures/libreims_vgpu.so`** (`c47853ab9291`) — **do not run with `instead` again (see 1a)**: `apply-row-h` (`pictures`), `SMELT_SHARED_ROWS=instead`, `SMELT_LANDING=instead`, `SMELT_UI_ROW_LEVELS=1`, `picture.rs` stride fix.
  - Note: `SMELT_UI_ROW` must be `1` (not `2`); `SMELT_SHARED_ROWS_TAKE=pictures` requires `SMELT_LANDING_ROWS=own`; `SMELT_UI_ROW_ANY=1..5` requires `SMELT_UI_ROW_MOST_US`.
- `run-1fae76c-timing` (`1504718af942`), `run-5122aac-timing` (`40bb3b586374`), `run-31676b8-timing` (`5acc0db072de`), `run-f44103c-timing` (`ca15226b2943`).

### Key remaining work to finish the driver (for 120 fps, Vulkan-free)
1. **Whole-frame row coverage without aborts:** handle uncopiable sources (ASTC / two-plane textures) when `screen` is included in `SMELT_SHARED_ROWS_TAKE` (split row instead of aborting all 1,451 rows), and eliminate CPU readback/rewrite in `place_levels_gpu` (`uilevels`).
2. **Close remaining ~30.5% coverage & small gaps:** run `ownblur1` and `ownrims1`, fix `twopic` draw 14 (`RGBA16F` ±1/255) and run `b1..b3`, fix `twobuf` `split` (test `LOAD_STATE + 0x40` / `U_EOR`), support remaining formats (`ui-texture-format:90`, `542`, `115`, `81`).
3. **Remove warmup friction & measure steady-state FPS:** `dry` (56.5 ms) and `beside` (18.1 ms) hold down mean FPS during startup; complete `picture1`'s 48 still + 12 moving timing rounds (the tool now goes to the home screen first; not yet tried on the phone).
4. **Final step — direct present without Vulkan:** once coverage approaches 100%, replace the Vulkan present bridge.

### iDroid's side
- Tree: `/Users/ecemnurerdem/idroid-build/iDroid`, branch `smelt-hybrid`, head **`4c1663d`** (`apply-row-h` applied, 17/17 files verified against `after-wh.sha256`; backup at `$PVRSP/hybrid/idroid-backup-20261231-1251`). **Local only, never pushed.**
- Additional uncommitted local edits in `work/src/reims-vgpu/crates/reims-vgpu-vulkan/src/` (`offload.rs`, `offload/chain.rs`, `offload/turn.rs`, `rt_platform/command.rs`) implementing `SMELT_SHARED_ROWS=instead` + `SMELT_LANDING=instead`.
- Upstream `tiann/iDroid` `v0.15.1` (`666fa2a1`) is fetched locally (**1,586 commits** ahead of our merge-base `b8ea4818`). Cherry-picking individual `ikernel` fixes (`6345d825`, `84e45529`, `35c6edf2`, `ae40c0d2`, `97674881`, `fe5454d0`, `8b866d30`, `704af1e7`) conflicted due to missing intermediate headers (`kernel/qos_nice.h`, `kernel/home_cores.h`, etc.); the temporary worktree/branch were deleted cleanly. Adopting `v0.15.1` requires rebasing/porting the Smelt GPU patches onto `v0.15.1` (and checking NDK r30).
- Go back only with the package's `go-back.sh`. **Never `git reset` in `work/src`:** those trees hold all of iDroid's patches uncommitted. Once `apply-row-f` is in, main's tests need the feature `pictures`.
- The trees `landing/wa` to `wh` are needed by the tests: keep them.

### Libraries for the phone (`$PVRSP/hybrid/landlib/`)
| Folder | Sum | For |
|---|---|---|
| `run-9dcaf93` | 94ca22679db4 | cpu1b, cpu2 |
| `run-1b166dd` | 807bee1153c0 | row4, ownrims1 |
| `run-1f4871b` | 4292ba745815 | ownblur1 |
| `run-f44103c-timing` | ca15226b2943 | picture1 |
| `run-5e35da5` | 4c162cb5a808 | whole1; built from `landing/wf`, all others from iDroid `2104e64` |

### Tests: how, and the last result
Everything heavy goes through `$PVRSP/onebuild.sh`, which queues builds so that the Mac is not overloaded, and waits below 10 % of its battery. Run the parts side by side in the background, from the main folder and on a commit:
```sh
. /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/env.sh
sh $PVRSP/onebuild.sh sh $PVRSP/hybrid/suitesall.sh ct-fast all every kmd smelt-cmd
sh $PVRSP/onebuild.sh sh $PVRSP/hybrid/suitespart.sh ct-fast2 planes noturn hybrid compiler
sh $PVRSP/onebuild.sh sh $PVRSP/hybrid/setsonly.sh
```
Passed, 0 failed: all 437, every 417, planes 411, noturn 395, hybrid 280, compiler 155, smelt-cmd 140, kmd 17; 12 of 12 feature sets. The first three ran on `7465f54`, the others and the sets on `2b252a3`; between the two only one test in `turn.rs` changed.
Against `landing/wh` with every feature: 394 passed, the 274 recorded jobs the same, the phone's build checked (`$PVRSP/hybrid/sources/rowahead/wholep.sh`; its `snap.sh` copies the worktree `agent-a7648c1598bf253e4`, so bring that to main's head first).
Every test runs before a push that touches code. Not pushed ever: the commits acb7840, 6ef53a8, 67ed28f, c9b5bc3, 256ba15 and anything on top of them; look with `git merge-base --is-ancestor`.

### Loose ends
- Branches and worktrees of Claude's helpers under `.claude/worktrees/` and `~/smelt-wt-*`: their work is in main as far as it was wanted. Not cleaned up; look before deleting. About 11 GB of the disk are free.
- `/private/tmp/claude-501/...` is emptied by the system. The old starter `go22.sh` there is gone and is not needed.
- Open on the Mac, but wait for the phone's answers: `uilevels.rs` in a row (`levelpic`), buffers in place in rows (`cpu2`), a second thread (`picture1`), loads of RGBA16F in rows of a pass's own size.

---

**Everything below is older** and kept for its findings. Section 2's rules still hold where 1a does not say otherwise; section 3's test figures and "known failures" are of 2026-12-17.

## Older: state of 2026-12-22 (`main` at `11b7aae`)

**Phone & ADB:**
- Pixel 10 Pro on **Wi-Fi ADB `172.19.5.82:5555`** (or USB `56111FDCH00BS1`; `shadow1/{install,collect,rollback}.sh` accept `ANDROID_SERIAL`).
- Staged base on phone: `/data/local/tmp/smelt-pm4/{tri.cmd, tri_va.bin, reload.bin}` (~1.26 MiB, `0666`).
- **Fast builds:** `[profile.dev-fast]` in `platform/hybrid-lib/Cargo.toml` (`c40a6df`) cuts incremental Android builds from ~90 s to **3.1–4.2 s**.

**BREAKTHROUGH `shadow79` (`f090f21`) — FIRST LIVE GPU PIXELS WRITTEN BY SMELT INSIDE `gpu-host`:**
- **`shadow72`–`shadow78`:** Isolated `pm4-32x32` inside `gpu-host` (`SMELT_KICK_PM4_32=1`); ruled out `780x1740`, `U_EOR`, `target_state`, `TA`, `MAP_SHARED`/`MAP_PRIVATE`, in-process Vulkan (`fork()`), and `TDM`. Confirmed `pm4.sh` (`rawtex`) passes `1024/1024 ALLOK` on the same phone and SHA-256 matches.
- **Root cause found in `pvr/rawtex.c:320`:** Bit-63 texture-state pages (`0xf0_0001_0000`, `0xf0_4000_f000`) MUST be mapped via `TextureStateHeap` (`6.33`), not `mem.alloc`. `pvrexec.rs` was skipping `0xf0_0001_0000` in `overlaps_hidden` before `TextureStateHeap` could write it!
- **`shadow79` (`f090f21`):** Classified bit-63 texture-state pages before `overlaps_hidden` and skipped `hidden_list` alloc for them. **RESULT:**
  `pm4-32x32-fork: res=Ok(Timing { kick_us: 1029, ta_us: 2153, d3_us: 2159 }) nonzero_bytes=2048 first8=[40, 00, 00, ff, 40, 00, 00, ff]` — exact `CLEAR_WORD = 0xff400000` written directly by PowerVR GPU into Smelt's `HostRegion` inside `gpu-host` (**2.16 ms**, 0 hangs/faults/crashes)!
- **`shadow80` (`780x1740` `displayPresent`):** `kick_us=630 ta_us=1521 d3_us=1607`, 0 hangs/crashes, still `nonzero_bytes=0`.
- **`shadow80`–`shadow81` (`ba64c82`):**
  - `pvrexec.rs`: logged `ts_bufs=2 (["0xf000010000", "0xf04000f000"])` and `f0-alloc` (`0xf0_4003_1000`, `0xf0_4086_f000` with `0x333`).
  - `iosgpu.rs`: wired multi-draw `guest_tex::bind_draw_textures` into `IosExec::kick` (verified 6 bindings in `shadow81`).
  - `vendorgrab.rs`: bumped `MAX_RETRIES` 1 -> 2 and added `RETRY` prefix for `"reach: state block not mapped"`.
  - `bridge.rs`/`caps.rs`: noted `81` (`BGRA8Unorm_sRGB`) mismatch between `hybrid.rs` and `caps::kept_bpp`.
  - **`shadow81` result:** `kick_us=713 ta_us=2413 d3_us=2416` (`accepted 1/1`, 0 hangs/crashes), `nonzero_bytes=0`.
- **`shadow82`–`shadow83` (`f074918`):**
  - `caps.rs`: added `81 => Some(4)` (`BGRA8Unorm_sRGB`) in `kept_bpp` and `pixel_format_info`; `bridge-pipeline:format` dropped `10/10 -> 7/7`.
  - `iosgpu.rs`: added `SMELT_KICK_SKIP_D3_PATCH=1` and `SMELT_KICK_SKIP_TS_PATCH=1` bisect switches.
  - Bisect table on `780x1740` `displayPresent`:
    - `shadow81` (`skip_d3=false, skip_ts=false`): `d3 = 3 us`, `nonzero_bytes=0`
    - `shadow82` (`skip_d3=true,  skip_ts=false`): `d3 = 617 us`, `nonzero_bytes=0`
    - `shadow83` (`skip_d3=true,  skip_ts=true`):  `d3 = 640 us`, `nonzero_bytes=0`
    - Confirms `build::d3` patch caused the 3 us early exit; with `skip_d3=true`, 3D genuinely runs ~620–640 us.
- **`shadow84`–`shadow85` (`c91a1b0`):**
  - `shadow84` (`skip_d3=1` + `SMELT_KICK_GREEN=1` on `780x1740`): `ta_us=2031 d3_us=2035`, `accepted 1/1`, `nonzero_bytes=0`.
  - **`shadow85` (`SMELT_KICK_PM4_32=1 SMELT_KICK_PM4_32_RELOC=1`):** **100% proved `U_EOR` + `target_state` relocation to `0x80_0080_0000` works on hardware!**
    `pm4-32x32-fork: res=Ok(Timing { kick_us: 1310, ta_us: 1831, d3_us: 1836 }) nonzero_bytes=2048 first8=[40, 00, 00, ff, 40, 00, 00, ff]` (**1.84 ms**, 0 hangs/faults/crashes).
  - Remaining gap is purely `780x1740` / `displayPresent` draw layer (relocation, `TextureStateHeap`, `U_EOR`, `target_state`, and `gpu-host` memory path are all verified).
- **`shadow86` (`85414e3`, `SMELT_KICK_PM4_780=1`):** **100% proved `780x1740` target writes real pixels inside `gpu-host`!**
  `pm4-780x1740-fork: res=Ok(Timing { kick_us: 792, ta_us: 1309, d3_us: 1311 }) nonzero_bytes=2304 first8=[40, 00, 00, ff, 40, 00, 00, ff]` (**1.31 ms**, 0 hangs/faults/crashes).
  Only remaining layer: `vcown::place_many` + `assemble_on` placing `displayPresent` on top of `pm4`.
- **`shadow87` (`5b844e1`):** Logged the exact 5 `assemble_on` blocks applied on top of `pm4`:
  1. `0xda0001d684(1w:bg USC start: tile mask)`
  2. `0xda0001d784(1w:prbg USC start descriptor (none))`
  3. `0xe000249400(16w:partial-render store program)`
  4. `0xed00000d18(1w:0xed entry word 2)`
  5. `0x8001d85118(1w:draw ISPA (bit 25 blend))`
  - Next: bisect `assemble_on` blocks vs `vcown::place_many` via `SMELT_KICK_SKIP_BLOCKS=1`.
- **`shadow88` (`66a6281`, `SMELT_KICK_SKIP_BLOCKS=1`):** Even with all 5 `assemble_on` blocks skipped, `displayPresent` returned `nonzero_bytes=0` (`ta_us=1795 d3_us=1961`). This **proves `vcown::place_many` is the sole remaining layer** separating `shadow86` (`2304 bytes`, `0xff400000`) from `displayPresent`! Also noted `passes.rs:648` `pass_spm` hardcodes `0x80_0036_f000 + 0x52e000 = 0x80_0089_d000` (overlaps `RELOCATED_TARGET_VA = 0x80_0080_0000`) — fix that when re-enabling `assemble_on`.
- **SMOKING GUN `shadow89` (`11b7aae`):** Logged `vcown::place_many` ops (`177 ops`) and found the exact root cause: **`vcown::place` overwrites `pm4`'s fixed `BG` (clear) and `EOT` (store!) programs with `displayPresent`'s draw programs!**
  - `0xda_0001_d680` = `pm4` `P_BG_DESC` (overwritten by `VDM w20-26 vertex PDS code`)
  - `0xda_0001_d700` = `pm4` `P_BG_CODE` (overwritten by `VDM w0-6 shared PDS code`)
  - `0xda_0001_d780` = `pm4` `P_EOT_DESC` (overwritten by `0xed entry word 0 (per-pixel)`)
  - `0xda_0001_d800` = `pm4` `P_EOT_CODE` (overwritten by `0xed entry word 3 (DOUTI block)`)
  - `0xe0_0024_9280` = `pm4` `U_BG` (overwritten by `vertex DOUT U -> USC`)
  - **Next fix:** Relocate `pm4`'s `BG`/`EOT` (`P_BG_*`, `P_EOT_*`, `U_BG`, `U_PRBG`) to free PDS/USC offsets and update `3D +0x1c8/+0x1cc/+0x1e0/+0x1e4` (or keep `vcown::place` from overwriting them) → first live `displayPresent` pixels!

**Progress `shadow66`–`shadow71` (`0cdc316`):**
- **`shadow66` (`a8c77be`):** Moved `RELOCATED_TARGET_VA` from `0x80_0200_0000` (bit 25 = 1) to `0x80_0080_0000` (bit 25 = 0, proven `usc_addr_words` range); kept `base_hi >= 0x80_0300_0000`. Also cleaned `guest_tex.rs` `unused_unsafe` and added `stb` VA to `vcown.rs` error. Clean run (`ta_us=1980 d3_us=3731`), still `nonzero_bytes=0`.
- **`shadow67` (`26a99ea`):** Confirmed `0xf0_4002_0000` is all zeros in `snap` (not `pm4`'s real `target_state`).
- **`shadow68` (`ff052dc`):** Scanned `snap.bufs` for `[f806221c, 00007c00, 0036f000, 4007c080]`, found real `pm4` `target_state` at **`va=0xf0_4003_1000`**, patched it with `build::target_state(&desc)`. Clean run (`kick_us=24 ta_us=1013 d3_us=1093`, 0 hangs/crashes), still `nonzero_bytes=0`.
- **`shadow69` (`cb667ed`):** Logged `kick-d3` confirming all `3D` fields (`rd=0x20070 bg=(0x1d680,0x1d700,0x20080) eot=(0x1d780,0x1d800,0x20090) f8=0x182900 h16=0x6cb w16=0x30b row=0x30b`).
- **`shadow70` (`0cdc316`):** Forced `0xff00_ff00` (opaque bright green) into `0x80_0039_71d0` (`clear_values`) via `SMELT_KICK_GREEN=1`; `ta_us=1367 d3_us=1467`, **still `nonzero_bytes=0`** — proving `3D` is not writing even the background clear to `0x80_0080_0000`. Confirmed `PvrExecutor::target_bytes` and `imports.import_at` readback path is clean.
- **`shadow71`:** `SMELT_HYBRID_KICK_SIZE=32x32` refused all `780x1740` `displayPresent` passes at `layout` (`89/89`), as expected; needs a standalone `32x32` kick path to test `pm4` baseline inside `gpu-host`.

**Progress `shadow59`–`shadow65` (`12bdfb5`):**
- **`shadow59` (`5e32d2f`):** Added `sm0` logging on `Hang` with `picture_read=true`; wired `guest_tex` module in `lib.rs`.
- **`shadow60` (`f6c4373`):** Verified `ta_buf`/`ta_ctrl` relocation was not the cause of the 60 ms TA HWR (`ta_us=58960`).
- **`shadow61` (`a716c70`):** Logged `kick-vdm` and `kick-consts+120`, proving `displayPresent`'s draw constants live at `VDM+0x48 << 2` (e.g. `0x80_01d1_e000`), not `pm4`'s `0x80_0039_7000`.
- **`shadow62` (`2281198`):** Derived `active_consts_base` from `VDM+0x48` and patched `state_record` (`sr0`/`sr2`) dynamically — **eliminated the 60 ms TA HWR** (`ta_us` dropped 60.8 ms → 1.86 ms, `d3_us=2095`, 0 hangs/faults/crashes).
- **`shadow63` (`9d305f5`):** Confirmed `U_EOR` (`0xe0_0024_a000`) is patched `2520019c 80000478 -> 0800019c 80000400` (`0x80_0200_0000`).
- **`shadow64` (`38e35b7`):** Found `cb` ends in `...ff0` so `s.find(cb, 0x1b0/4)` missed the page boundary; logged `nonzero_bytes=0`.
- **`shadow65` (`12bdfb5`):** Switched lookup to `cb+0x120` (confirmed `kick-consts patched old=(0x80000018, 0x36, 0x0) -> tx=25 ty=55`); still `nonzero_bytes=0` in `0x80_0200_0000` (`ta_us=2522 d3_us=2730`).

**Progress `shadow54`–`shadow58` (`42caf8a`):**
- **`shadow54` (`1935340`):** First live `780x1740` pixel comparison (`guest-tex0 bound va=0x8004000000 5428800 bytes`, `replay-kick: ok d3_us=1991`, `shadow-compare: bad=1357200 sm0=[00..00]`, 0 crashes).
- **`shadow55` (`59f6d0d`):** Patched `snap.parts["3D"]` size/`ta_ctrl`/PBE words for non-32×32 targets; `sm0` still all zeros.
- **`shadow56` (`b736ebf`):** Found & fixed `hidden(d)` `readback` buffer overlapping `snap.buf[14]` (`0x80_0137_8000` vendor draw-state buffer), patched VDM viewport/scissor, and split `bridge-pipeline` refusals into `multisample`/`depth-stencil`/`format` (proving 100% of `bridge-pipeline` refusals are `depth-stencil`).
- **`shadow57` (`203a597`):** Raised `vendorgrab` scratch-draw wait from 250 ms to 1000 ms; with `SMELT_HYBRID_TIMEOUT_MS=2000`, `snap.buf[14]` is no longer skipped, `replay-kick: ok d3_us=2258`, `sm0` still zeros.
- **`shadow58` (`42caf8a`):** Found & fixed `TA state_record` pointing at all-zero `0x80_0002_0d80` instead of `pm4`'s `0x80_0002_0e00`, plus `consts` (`0x80_0039_7000`) `32x32` tile counts/viewport; relaxed `bridge-pipeline:depth-stencil` when no draw has DS enabled; added `guest_tex.rs` multi-draw texture binding helper. First real `780x1740` TA+3D execution ran (`ta_us=59790 d3_us=59795 timed_out=false picture_read=true`, 0 crashes), stopped at 5 ms/20 ms hang limit for investigation.

**Earlier breakthroughs (`c4c316c`):**
1. **LIVE 5.4 MB iOS `StorageMode::Private` GUEST TEXTURE BOUND & RENDERED ON POWERVR GPU WITHOUT VULKAN (`shadow53`, `accepted 1/1`, `1.87 ms`, 0 crashes / 0 faults / 0 hangs):**
   - `RELOCATED_TARGET_VA = 0x80_0200_0000` + `U_EOR` patching (`88ae805`): `snap.buf[7..13]` no longer skipped.
   - `ReplayKicker` `kick_start` derived from actual GPU `d3_us` (`6265c2a`): eliminated false `Sync` timeout from setup time.
   - `metal2vulkan-runtime`: added `Texture::get_bytes_any` (permits `StorageMode::Private` readback, still refuses `Memoryless`) + lazy `RecTexture::bytes` in `offload.rs`/`offload_rec.rs`.
   - `vcown::find`: `TEXSTATE`/`IMGSTATE` 16×16 scratch texture scanner (`70def6e`) + `tex_state_va` page inclusion (`c4c316c`) → **`ts_va=0xf04086f4a0`**.
   - `vcown::place_many` multi-draw VDM stream chaining (`52b85a9`, `dd17585`): **`layout` refusals dropped to 0**.
   - `bridge.rs`: no-op `DepthStencil` accepted (`70def6e`): **`bridge-depth-stencil` dropped from 39/155 → 0**.
2. **Offline captures & field solver:**
   - `capsvtex` (10 single-var sampler jobs, 18 s): `tex.py` now 138 records, 1503 one-var pairs, **0 noise / 0 unknown**.
   - `alu_capture` (150 ALU shaders) + `alusv` (25 single-var ALU shaders, 13 s, `$PVRSP/alu/out_sv`), merged in `pvr/tools/solver/alu.py` (`f8cd8f5`): `fmul/32b` **0 unknown bits**, `fmulk/32b` `dst` decoded, `int/64b` `hi/lo/dst` decoded.
   - `capds1` (4 depth/stencil jobs, 4/4 PASS, `$PVRSP/capds1/out`): exact 20-word diff identified.

**Immediate next steps (in order):**
1. **`shadow66` — test bit-25=0 target VA:** `RELOCATED_TARGET_VA = 0x80_0200_0000` has bit 25 set (unproven in `smelt_cmd::size::usc_addr_words`); move it to a bit-25=0 VA (`0x80_0080_0000` or similar) to check if `0x80_0200_0000` stops returning `nonzero_bytes=0`, then verify `shadow-compare` (`bad=0` pixel-diff) on `displayPresent`.
2. **First real `Replace` pass:** Once `bad=0` is verified on `displayPresent`, enable `SMELT_HYBRID=replace` for that pass.
3. **Generalize guest data binding & multi-draw:** Per-draw guest buffers/textures + `bridge-pipeline` / MSAA for Home & Control Center.

---

(2026-12-17 the work went from Gemini back to Claude; on 2026-12-30 the user gave it to Gemini again.) Older steps and results: `HISTORY.md`.

## 1. What this is

The user runs iDroid (iOS on their own Pixel 10 Pro). Smelt is to take iOS's Metal calls straight to PowerVR GPU commands, without Vulkan or
metal2vulkan in between (the user's decision). We learn the hardware by capturing what the vendor driver sends, derive rules from some captures,
test the rules on others, then build our own commands and programs.

**What works:** own submits without the vendor's user-space libraries (fill, compute, triangles, textured triangles), and a compiler from iOS's
shader format (AIR) to GPU code for a limited set of shapes.
**What does not exist yet:** any iOS frame drawn by us. Nothing is connected to the running iOS.

| Measure (recorded iOS UI, 135,490 pipeline binds) | Now |
|---|---|
| compiles with our compiler | 25,329 = 18.7 % |
| drawable from end to end by our rules | 300 = 0.2 % |

These are counts on a recording, not pictures. Definitions, command and ranked blockers: end of `IOS-SHADER-NEEDS.md`.

## Older: state of 2026-12-18, 05:35 (read before sections 4 to 6)

Decision: shaders = iOS AIR -> metal2vulkan SPIR-V -> vendor compiler on the phone; commands, memory, submit, sync, present = ours. Own compiler paused.

**Proven on the phone:** `vcomp` PASS, `vcown` v2 PASS (our job with vendor programs: TA 1 ms, 447488 words equal), `capst` 28/28, `capfmt` 10/10,
`capmix2` 27/27 + 2c 5/5, `capmix3` 14/14, `captw` 8/8, `capfbc`, `vcomp2` 4/4, and today `caphome1` 3/3, `caphome2` 4/4, `capcw6` 8/8 PASS, `capfbc2`
8/8 PASS. 90.4 % of home binds convert. iOS-on runs: `count1` (hook silent, fixed a7e4682), `count2` (5077 passes, all declined; refusal list drove the
bridge work). Details: `PHONE-RUNS.md`.

**Built offline (all on main):**
- Bridge (08ff35d): buffer offsets, drawPrimitives, disabled depth-stencil, drawIndexed instanceCount 1; summary/perf lines on stderr; c0 70/80, 1 or 3 atts.
- Vendor program grab inside gpu-host: `vendorgrab.rs` (2a9d224) + phone pieces `vgrab_phone.rs` (739104e): GOT ioctl interposer on `/vendor/` libs,
  PMR read only with flag 0x10, one 16x16 scratch vendor draw per new pipeline, cached by ProgKey. Never run on the phone yet.
- `vcown::find` accepts 11 of 12 home m2v dumps (dcb8f13); refuses pblit (one dump); glass is found but `place` lacks its second program page.
- Compute word 6 = 0x1001 | (gs mod 64) << 26 (a775bb0); group sizes other than 32 still refused (K0 bit 20). FBC/plain uploads non-square (71ce0bb,
  23136ae; W/H words were swapped before); 32x8-type FBC shapes refused (two rules fit).
- Replace mode: `present_route` wired (b61927e), `Routing` only with SMELT_HYBRID=replace, kill switch SMELT_HYBRID_DIRECT=0 (ab0b253), reims present patch
  always still calls vkQueuePresentKHR. The surface locator places nothing yet (layout unmeasured), so Direct cannot happen. `target_owner.rs` (1b5ce22):
  a chain of passes goes Smelt only if all are accepted; phone form LearnedOwner(N). On run1/count2 the mixed frames go all vendor.
- Field solver `pvr/tools/solver/` (f02a06f): 1.5 s, reproduces 6 of 10 hand fields; next captures listed in $PVRSP/solver (sampler jobs useful now, ALU later).

**iOS-on shadow runs (2026-12-18):** `shadow1` 05:00 and `shadow2` 05:17, both rolled back to 5eb6f4ad, no gpu-host crash. Interposer patched 6
ioctl slots incl. `libsrv_um.so`. Window images: 10 x RGBA8 (vkformat 37) 780x1740; map candidates by size only (which one is the image: unmeasured).
shadow1: every pass refused at an empty iOS table (fixed 624a7e6: table open by default). shadow2: 0 passes reached plan+find ("shadow-planned");
`Shader fixed_vert+fixed_frag` still refused with no cause printed; those passes are atts=3, samples=2 (MSAA, unsupported); UI slow (exec ~10 ms/pass,
25-60 % of a core, present gaps 1-2 s). 794 `smelt-chain:` lines logged for ranking a single-element target.
Also today: capsamp1 20/20 -> sampler address modes, aniso, maxLod, lodBias decoded (94a2a32); 1-bit rule added (user decision, SOLVER-NOTES 697eb87).

**In progress:** shadow perf (cheap early checks, cached refusals, budget before copies; target <200 us per declined pass), shader refusal cause, MSAA
refusal class, top-3 single-element chains; MSAA capture batch `capmsaa1` (prepared, not run).

**Next, in order:** (1) shadow run 3 (needs yes): UI speed normal, refusal cause, shadow-planned count, chain ranking; (2) close the chosen chain's gaps
(likely an offscreen fmt80 target that the vendor composite reads, so no Direct present needed); (3) our submit in shadow (separate yes); (4) replace
run of that one chain (separate yes); (5) MSAA support from capmsaa1.

**Other facts:** Mesa Volcanic XML is a hint only. Pipeline binary unusable (feature 0). Long-run test tool not needed. iDroid branches smelt-hybrid and
smelt-hybrid-v010 are local only (user: don't push, no fork). Phone stays on v0.9.

## 2. Rules from the user (keep them)

- The user writes Turkish. Answer in plain, short Turkish; big picture first, little detail. Say openly when something was wrong.
- **Own submits to the GPU in shadow mode have a standing yes** (the user, 2026-12-22; before that each one needed its own). A bad command can
  still reset the GPU or reboot the phone: stop on any sign of it and ask. Replace mode still needs a yes each time.
- iOS must be off for every GPU run: `adb shell 'ps -A -o NAME | grep -c ^libikernel'` must print 0. Ask the user to shut it down.
- Stop everything on a hang, a fault, a reboot, lost adb. A hang is: with iOS off a fence later than 5 ms after the submit call (or 20 ms in total); in
  shadow and screen mode later than 50 ms, or none in 300 ms (the user, 2026-12-22 and 23; PHONE-RUNS "Changed rules"). Do not rerun
  without a cause and a new yes. `/Users/ecemnurerdem/idroid-build/PHONE-STOP` blocks all run scripts; it is in place now.
  Lock: `/Users/ecemnurerdem/idroid-build/phonelock.sh take NAME [min] | release NAME | status`.
- Never kill processes by name or pattern (it once closed the user's apps). Only exact PIDs you started.
- The phone's internet is metered; ask before downloads. Never run `rustup`; use the installed toolchain and `cargo --offline`.
- No vendor program listings and no iOS recordings in git. Single instruction encodings with named fields are fine; mark each as proven, seen
  once, or not understood.
- **Commit and push your work yourself** to `main` of this repository (`metinxsezdin/smelt-gpu`), without asking each time (the user's wish).
  Small commits by path, after the tests; `git pull --ff-only` first. Look at `git diff` before each commit: no vendor programs, captures,
  iOS recordings or keys. No force push or history rewrite, and do not make the repository public, without asking.
- **Use as little of the user's quota as possible** (the user's wish; this replaces any older note about always working in parallel):
  - One task at a time, in the order of section 6. No parallel agents unless the user asks.
  - Read only the section you need: search with `grep -n`, then read those lines. Do not read `HISTORY.md`, `PHONE-RUNS.md` or whole notes files
    from start to end. Never print captures, logs or full test output; filter to the lines that matter.
  - Run only the tests of the part you changed; all suites once before a push that touches code.
  - Do not repeat analysis whose result is in the notes. Write new results there, short, so nobody has to redo them.
  - Short answers to the user. If two attempts at a problem fail, stop and ask instead of trying on.
- Ask before any change to iDroid. Its tree `/Users/ecemnurerdem/idroid-build/iDroid` is read only for this work.

## 3. Where things are

| What | Where |
|---|---|
| This repository (private) | `https://github.com/metinxsezdin/smelt-gpu`, local `/Users/ecemnurerdem/pixel10-powervr-driver` |
| Captures, prepared inputs, run scripts, logs (4.3 GB, Mac only, not in git, no other copy) | `/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17`, see its `INDEX.md` |
| iOS recording (Apple shaders and screen contents; Mac only, private) | `/Users/ecemnurerdem/idroid-m0/run1` |
| iDroid patches, benchmarks and **the signing key** | separate private repository `idroid-pixel10-handover` |
| Phone | `ANDROID_SERIAL=172.19.5.82:5555` (Wi-Fi adb; the address can change) |

"SP" or a path under `/private/tmp/claude-501/...` in older notes means the durable folder above. The temporary original is lost at a reboot.

Parts: `compiler/` (AIR to GPU code), `smelt/smelt-cmd` (commands, passes, placement, whole job inputs), `smelt/smelt-compute`,
`smelt/` (kernel interface), `platform/` (iDroid's Platform trait), `pvr/tools` (analysis and checks), `pvr/*-NOTES.md` (what was measured).

```sh
export PATH=$HOME/.rustup/toolchains/nightly-2026-11-03-aarch64-apple-darwin/bin:$PATH
. /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/env.sh    # capture data; tests that need it SKIP silently without it
for d in compiler platform smelt; do (cd $d && cargo --offline test); done
```

Test state with `env.sh` sourced: compiler 77 pass; platform 24 pass, 1 fail; smelt 73 pass, 2 fail, 2 ignored. **Known failures:**
- `smelt-cmd` `draw_tri`: `draw_32_equals_tri` (334 packets instead of 330) and `draw_matches_phone_version`. They fail since commit 6efee4f, which
  made the render allocate its own SPM buffer. Probably an intended change the reference does not know, but nobody has shown that yet:
  explain the four extra packets before changing the test.
- `platform` `fences_under_the_limits_complete`: depends on timing; failed in the full parallel run, passed 3 of 3 alone.

Without `env.sh` everything is green because these data tests skip.

## 4. Last results on the phone (2026-12-17, 20:51, all through our runner `rawtex`)

| Own run | Result |
|---|---|
| fin_rgb, fin_a: the two most used iOS sampling shapes, **pixel program from our compiler** | right, 1024 of 1024 pixels each |
| fma2: last step of the blur; vendor's program words, our data | right, 1024 of 1024; write word 805360ea works |
| sepA, vbtex2: present (copy to screen) with our vertex program and a vertex buffer | **nothing drawn**, no hang, no fault |

In the three runs that passed, the vertex program and the base of the job are still the vendor's. Every run ever made: `PHONE-RUNS.md`.

## 5. Present job blank-drawing issue — SOLVED (2026-12-17)

- **Root cause**: `smelt-cmd/tests/present_job_local.rs` only copied 1 word of `0xed` entry word 3's 6-word DOUTI block (`0xda0001dc80..0xda0001dc94`, zeroing words `+8..+0x14`), and `pvr/tools/gfxreach.py` missed the truncation because word 1 (`0` = high word of non-last W issue) tripped `pds_prog`'s `if x == 0: break`. That affected both the vendor-VS (`present_a`/`present_b`) and `vp_tex` (`sepA`/`vb_rawtex_pm`) assemblies.
- **Phone proof**: Starting from passing `present_c` (`fill_32x32` + PM meta page `0xfa00002000`), `bisect_1` (`present_b` + `0xda0001dc88..94`) passed **1024/1024** (`HASH 3291e26c`, TA 18 us, 3D 9 us). `bisect_2` (`present_c` with only `0xda0001dc88..94` zeroed) gave 0/1024 + 58952 us 3D fence (`PHONE-STOP` left in place, clean recovery). Optionality of `0xf000010000 +0x00` was not separately tested due to `PHONE-STOP`.
- **Fixed**: `gfxreach.py` (`douti_block`) and `present_job_local.rs` (6-word copy at `0xda0001dc80`, `reachdiff.py` 0 diffs at `32x32` & `780x1740`). See `pvr/TARGET4-NOTES.md` section 15 and `PHONE-RUNS.md`. Next step `own16` (RGBA16F) is prepared in scratchpad `$B/h16/own16` and waiting for user go.

**2026-12-18 decision (user): first goal is the new path.** Shaders: iOS AIR -> metal2vulkan SPIR-V -> vendor compiler on the phone at runtime (nothing vendor in git); commands, memory, submit, sync, present: ours, no Vulkan API. Own compiler work (the list below, items on shader encodings) is paused. Proof in progress: `$PVRSP/vcomp/` (vendor capture of the home-screen pair), then own submit with vendor programs + our PDS data.

## 6. Next steps, in this order

1. **Targets of the iOS passes:** DONE offline. Shape B reached-word diff is 0, but with the USC programs, literals and some PDS
   blocks taken from the capture (`examples/pass_assemble.rs`), so the pass words are ours, the shader parts are not yet. 3-target c0-only
   layout checked against 7 captures (`tests/passes.rs`, `ios_3target_c0_only_against_captures`).
2. **Connect compiler and command side:** DONE (`platform/src/pvrtex.rs`, `fin_frag_job`). map `isel::BlockWord` to `draws::ConstSrc` in `platform/` (`pvr/DRAWS-NOTES.md`, last section).
3. **The present job:** SOLVED (section 5); the same 1-word copy was also fixed in `examples/tex_job.rs`.
4. **First own RGBA16F target:** DONE (`own16_b` PASS 1024/1024 at 22:54; linear EOT target VA rule encoded in `size::usc_addr_words`).
5. **In-place reads:** `path_blit` (6,202 binds) and `fixed_frag_lph_cph` (19,192 binds): `pvr/INTR-NOTES.md`, last section. For `path_blit` the
   compiler recognises the shape and refuses it. A version that returns the captured program group by group exists only locally
   (`local_only/path_blit_copy.patch` in the durable folder): it is a copy of the vendor's program, so it must not go into git. Its groups have to
   be rebuilt from decoded fields first.
6. **Vertex side:** instance id and vertex id lower to attributes, but the draw side does not bind those attributes yet; a capture batch `valu4`
   for min/max/divide/compare is prepared (`pvr/VERTEX-NOTES.md`, last section).
7. **Blur pair 020335d65f** (30 % of passes): `pvr/ISA-FRAG-NOTES.md` 8. The write word of its last step now works in an own run; a 13-tap blur
   needs 39 literals, 27 are proven.
8. Then show the first frame: milestone M5 in `METAL-DESIGN.md`.

## 7. How to work here without fooling yourself

- Freeze and hash a prediction (picture and words) before opening a result; keep some captures held out. Several rules that fitted well failed
  on held-out data.
- Change one thing per own run. The present failure took longer because two things changed at once.
- Build own inputs with `pvr/tools/ownjob.py`; check them with `ptrcheck.py --strict-spm` and `pageclass.py`. How to write a guarded run
  script, with exit codes: `pvr/TARGET4-NOTES.md` 14.2.
- Capture exactly what iOS uses (types, buffers, attachments): look in the recording first. Two batches had to be repeated for this.
- A passing test may have skipped its data: check that `env.sh` was sourced.

State of each area, with evidence and next commands, is in the section "State at handover 2026-12-17" of: `IOS-SHADER-NEEDS.md`,
`INTEGRATION-NOTES.md`, `compiler/BACKEND-NOTES.md`, and in `pvr/`: `DRAWS`, `ATTACH`, `INTR`, `SAMPLE` (7), `ISA-FRAG` (8), `VERTEX`,
`TARGET4` (14.2) `-NOTES.md`.

### Brief for helper agents (cheaper model, e.g. Sonnet at low effort)

Give routine work (reading, running tests, pre-run checks, word compares) to a cheaper helper with these facts in its brief; without
them a test helper stalled three times on 2026-12-17. Keep debugging, new code and the last check before a phone run on the main model.
- Rust: `export PATH=$HOME/.rustup/toolchains/nightly-2026-11-03-aarch64-apple-darwin/bin:$PATH` (platform/ does not build on stable);
  `cargo test --offline --no-fail-fast`.
- Data: `. /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/env.sh` first, or data tests skip silently.
- A separate worktree must sit next to the repo, e.g. `/Users/ecemnurerdem/smelt-wt-test`: compiler/ and platform/ find `metal2vulkan`
  through a relative path (`../idroid-build/...`). Remove it afterwards.
- Known results at b6e2b8d: compiler 85 pass; platform 27 pass (nightly); smelt about 85 pass, 2 fail (`draw_tri`: `draw_32_equals_tri`, `draw_matches_phone_version`,
  old), 2 ignored.
- Always in the brief: no phone, no scripts from the scratchpad, never kill processes by name, no rustup or downloads, no commit or push.

## 8. Before sharing or publishing

- Giving another assistant or person access is sharing. The iOS recording contains Apple's shaders and screen contents; the durable folder contains
  vendor driver memory. Whether either is shared is the user's decision.
- The signing key is in `idroid-pixel10-handover`: keep that repository private, or replace the key before sharing it.
- This repository's git history contains a few vendor program pieces, listed at the end of `HISTORY.md`; clean them up before going public.
- There is no licence file yet.


## 9. Session Update (2026-12-22, `shadow90`–`shadow96`, `main` @ `778b92e`)

### Current state
- Repo `metinxsezdin/smelt-gpu` `main` is at **`778b92e`** (built, pushed, and installed on phone).
- Phone ADB: wireless `adb-56111FDCH00BS1-odBMq6._adb-tls-connect._tcp`.
- Phone is clean: `dev.idroid.panel` is force-stopped and `files/gpu-host.args` is restored to clean defaults (no `SMELT_HYBRID_KICK=1`).

### Key findings & proof
1. **Live `780x1740` pixel write PROVEN inside `IosExec::kick` (`bb908cf`):**
   - `SMELT_KICK_USE_BASE_SNAP=1` (bypassing `vcown::place_many`) produced:
     `ok kick_us=490 ta_us=917 d3_us=1199 target_va=0x8000800000 size=780x1740`
     **`nonzero_bytes=3053700 first_nz=Some((0, 64))`** (`sm0=[40, 00, 00, ff, 40, 00, 00, ff]`).
   - This proves `kicker.kick`, `780x1740` relocation (`0x80_0080_0000`), `state_record`, `consts`, and `target_state` are all healthy.
2. **Exact root cause of `nonzero_bytes=0` in `vcown` path:**
   - `shadow90` (`4589054`) relocated `pm4`'s BG/EOT to `0x1dc80..0x1de00` / `0xe0_0024_9e80..9f00`, which gave `nonzero_bytes=0` even with `32w`/`64w` copies (`shadow95`, `SMELT_KICK_RELOC_BG=1`).
   - `shadow91` verified `BG_DESC` / `EOT_DESC` word encoding was exact (`old=[000924a0,...] new0=0x927a0`, `old=[000924c0,...] new0=0x927c0`).
   - `shadow93` (`SMELT_KICK_SNAP_DIFF=1`) + binary search via `SMELT_KICK_RESTORE_BUFS`:
     - Restoring `3D,0x8000020000,0xeb00002000,0xda0001a000,0xda0001f000,0xda00020000,0xe000246000` produced **`nonzero_bytes=576776`** (`sm0=[40, 00, 00, ff, 40, 00, 00, ff]`).
     - `snap-diff-3D` showed **only** `+0x1c8:0x1d680->0x1dc80 +0x1cc:0x1d700->0x1dd00 +0x1e0:0x1d780->0x1dd80 +0x1e4:0x1d800->0x1de00`.
3. **`shadow96` (`778b92e`):**
   - `platform/src/vcown.rs`: Added `PM4_PROTECTED` (`0xda_0001_d680..0xda_0001_d880` and `0xe0_0024_9280..0xe0_0024_9380`) so `place()` / `place_many()` skip overlapping writes. On device, 7 overlapping ops were cleanly skipped (`ta_us=2112 d3_us=2262`, no hang), but **`nonzero_bytes=0`** because skipping omits the draw's own PDS/USC words at those VAs.
   - `smelt/smelt-cmd/src/passes.rs`: Fixed `pass_spm` overlap for `(780, 1740)` by bumping `0x80_0080_0000..0x80_00d3_0000` to `0x80_00d3_0000`.
4. **Parallel read-only audits completed:**
   - `platform/src/vendorgrab.rs:224`: `scratch draw started, not done in 1000 ms` (~1/3 cold boots) is `recv_timeout(self.wait)` expiring while the draw is still in flight; doc notes 500 ms hook budget vs `wait: 1000 ms`.
   - `platform/src/bridge.rs` / `caps.rs` / `iosgpu.rs` full-UI blockers:
     - `samples=2/3` (MSAA): hard refusal at `bridge.rs:209-211` + `caps.rs:37` (1x only).
     - `atts=2/3`: `bridge.rs` already accepts multiple color attachments; downstream `iosgpu.rs` (`Format::Bgra8` single target) is the limit.
     - `depth-stencil`: refuses at `bridge.rs:212-227` when `any_draw_with_ds == true`; `LoadAction::Load` needs `reload.bin` + `target_state`.
     - `format`: add remaining iOS `MTLPixelFormat`s to `caps.rs:78-86` (`kept_bpp`).

### Next steps for Claude
1. **First live `displayPresent` pixels through `vcown`:** Instead of skipping `PM4_PROTECTED` words in `vcown.rs`, **relocate the draw's** PDS (`0x1d680..d880`) and USC (`0x249280..9380`) blocks to free offsets and repoint the VDM/0xed references, leaving `pm4`'s BG/EOT untouched at `0x1d680..0x1d800` / `0xe0_0024_9280..9300`.
2. Verify `shadow-compare: bad=0` on `displayPresent`, then enable `SMELT_HYBRID=replace` for that pass.
3. Expand toward full UI: MSAA (`samples=2/3`), multi-attachment (`atts=2/3`), `depth-stencil`, `LoadAction`, remaining `kept_bpp` formats, and cold-boot `vendorgrab.rs:224` timing.

## 10. Session Update (2026-12-22, `shadow97`)

- **Section 9's next step 1 is done, and it did not give pixels.** `vcown::place` moves the draw blocks that overlap pm4's programs to
  free slots and repoints VDM w2/w22, 0xed w0/w3 and the DOUT U word (`relocate`). The offline test
  `a_draw_over_the_pass_programs_is_moved_whole` passes and the phone log shows the moved words, but `nonzero_bytes=0`.
- Section 9 missed two things, both fixed: the live draw's PDS data (0xda00022000 / 0xda00023000, varies by boot) was **never placed**, and
  pm4's pass also uses USC 0x249380 and 0x249400 (kept range now ends at 0x249440).
- `nonzero_bytes=0` cannot tell "nothing written" from "zeros written": the target started as zeros. The target is now filled with 0x5a,
  the log gives `unwritten` / `zero` / `first_other`, and `guest-tex0` gives how many source bytes are not zero. Earlier runs' zeros have
  the same ambiguity.
- One phone run may need several scratch draws: `no USC program reached` and `state block` errors are retried (4 tries).
- The `platform` lib tests compile again and all pass (79). Two had old expectations (snapshots: any thread's kicks, small buffers first).

### Root cause of every empty shadow kick (`shadow98`-`shadow104`)

**Every shadow kick up to `shadow100` placed the wrong draw.** `vcown::find` read the VDM stream at the fixed 0xeb00002000. In a live process that
is iOS's first pass (780x1740, two or more draws), not our 16x16, 3-vertex scratch draw. Proven with the raw grab of `shadow101`; the target
filled with 0x5a showed the GPU wrote no pixel at all (`shadow98`, `shadow100`). Now found through the kick itself: TA +0x18 -> state record -> w0 << 3 =
state block + 0x90 -> the stream that names that block. Result: 8 of 8 grabs usable in `shadow103` (before: about half refused, the rest wrong).

Learned from the live grabs (`$PVRSP/hybrid/shadow1/kick/shadow101..104/smelt-grab`, offline tests `the_live_grab_gives_the_scratch_draw`,
`live_grabs_found_and_placed`):
- 0xed word 0 bit 31 = bit 7 of the fragment PDS code address (word 1 is address >> 8).
- State block +0x90 word 0 from bit 14 up counts the process's render targets: the pass's, so the base's words are written there.
- y-flipped viewports: scale y negative at +0x2c, the second VDM rectangle ends at 2 H. iOS's tile word 0x600036 equals ours.
- Textures and samplers: metal2vulkan's `docs/RESOURCE-ID.md` describes the pushed {index, word} and the arrays. In GPU memory: sampled image i at
  0xf040010000 + 0x20 i, sampler i at 0xf040810000 + 0x10 i (checked on 10 of 10 scratch draws). Read that document before decoding pushed data.

### FIRST MATCHING FRAME: `shadow108` (2026-12-22 04:21), `shadow-compare bad=0`

Smelt's own submit of iOS's `displayPresent` pass (780x1740) equals the Vulkan picture in all 1,357,200 pixels, 3 of 3 frames, no hang
(d3 804-1188 us after the kick starts). The frame is the boot logo: 225 colours, all grey. What it took after the right draw was found:
- `shadow105`: the pushed buffers (0x8000573000, 0x8002386000) were not mapped; the GPU drops the whole render on an unmapped read.
- `shadow106`: mapped, and every pixel is written (the clear colour, because the scratch draw's vertices are zeros). pm4 alone as control also writes.
- `shadow107`: the guest's vertices bound (`guest_tex::bind_present_vertices`), but the image and sampler elements were at the wrong addresses.
- `shadow108`: right addresses, `bad=0`.

**The same on a coloured frame: `shadow110`, the iOS home screen, `bad=0`** (86,074 colours, 57.6 % of the pixels coloured). `shadow109` had red and blue
exchanged: the target was always built as BGRA8, c0 is RGBA8 (70). The kicker now takes the pass's format (`Kicker::set_format`, 70 and 80 only).
`SMELT_KICK_AFTER_S=25 SMELT_KICK_COLOUR=50` hold the submits back until a frame with at least 50 per mille of coloured pixels. A still home screen
presents almost nothing, so one frame per run is what to expect.

### ON THE SCREEN: `shadow113`, `shadow114` (2026-12-22 04:47, 04:50), replace mode

Smelt's pictures of the display's pass reached the phone's screen, seen by the user and in screenshots (a green square, `SMELT_MARK=1`, marks our
frames). `shadow114`: 382 frames in 45 s, no hang, no fault, then back to Vulkan by itself. 11-18 frames a second while swiping (Vulkan: up to 82).
- **iDroid needed a patch** (local commit on `smelt-hybrid`, `offload-replace-mode-draws-over-a-window-s-image-befor.patch`; also applied in `work/src`):
  the old replace wrote with the CPU after the present, into a Private image, which was refused silently. It would have counted "Replaced" and shown Vulkan.
  Now `commit` waits for our pixels (100 ms at most) and copies them over Vulkan's drawing in the same command buffer. Vulkan still draws every pass, so any
  refusal or fault leaves Vulkan's picture.
- `work/src/reims-vgpu` and `work/src/metal2vulkan` held uncommitted changes before (Private readback, `RecTexture` reader); saved with the new one in
  `$PVRSP/hybrid/idroid-backup-20261222/`. They are in no patch file yet, and the library needs them.
- `shadow113` stopped after 22 frames on a false alarm: `Sync::finish` timed a decided fence again by wall clock. The GPU had taken 1.5 ms. The limits
  (5 ms / 20 ms) are unchanged and are checked where the job runs.
- Guards in replace: `SMELT_KICK_FOR_S` (60 s), the hook's own off switch, and a picture with an unwritten pixel is refused.

**In motion (`shadow112`, shadow mode, 40 frames while swiping, all different): 23 with `bad=0`, 15 with 110-166 pixels off, 2 with 48,845 and 74,880.**
The odd pixels lie in the page dots or in one band of 96 rows, so our copy of the frame is probably one of iOS's partial updates earlier or later than the
one Vulkan sampled (not proven). It matters when the last frame before the screen goes still is the odd one.

**Time per frame** (medians, 99 frames of `shadow114`): texture copy 7 ms, placing 2 ms, patching 2 ms, `run_replay` 16 ms (contexts, free lists and about 45
buffers made and freed per frame), GPU 1.5 ms; layout to fence 27 ms. An optimised build changes little (`shadow113`).

**What it does not show yet:** any other pass (iOS's UI is still Vulkan's; Smelt draws the last step), our own shaders (still vendor compiles), and speed.
Displaying needs displayPresent's two buffers only (`bind_present_vertices`); other shaders need the general push layout (`PipelineInterface::push`).

### Straight into the screen's buffer: `shadow117` (2026-12-22 05:05), `SMELT_SCREEN=1`

Over 600 frames in 35 s, no fault, 20-28 frames a second while swiping (`shadow114`: about 12-20; Vulkan: up to 119). There is no copy of the picture any more:
the job's target is the `AHardwareBuffer` the app shows. No iDroid change was needed.
- gpu-host's window is an `AImageReader`'s (iDroid `gpu/host/display_out.hpp`). gpu-host names our library first in its DT_NEEDED, so
  `platform/hybrid-lib/src/reader.rs` provides `AImageReader_newWithUsage` (adds a CPU usage: linear buffers) and `AImageReader_acquireNextImageAsync`:
  each frame passes there before it goes to the app, and after Vulkan's fence our job draws over it.
- `platform/src/screen.rs`: the executor queues the frame's job, the present hook ties it to the present, the reader draws it. A lost present is
  noticed because a window image is always the same buffer. Any refusal keeps Vulkan's picture; a hang or fault turns it off for the session.
- The buffer is 780x1740 in rows of 800 pixels, two descriptors, the first is the dma-buf (11.0, flags 0x3). The target takes the row's width (800), the
  viewport and scissor the picture's. `Desc::force` is set for it: the guard concerns the partial-render program's USC words, which this job has from
  `ios_pass`; test `a_target_as_wide_as_a_screen_row_changes_only_its_width` holds that only the known width fields change.
- The reader's own limit still applies: the picture is made while gpu-host holds its display lock, and a linear buffer costs Vulkan its compression.

Time per frame (medians): on the executor 11 ms before the present (texture copy 6 ms, placing and binding the rest), then 17-18 ms in the reader
(`run_replay` 15 ms, patching 2 ms; GPU 1.5 ms).

### One session for all frames: `shadow118`, `shadow119` (2026-12-22 05:13, 05:16). STOPPED at the 5 ms limit

`draw::job::Session` (`platform/src/pvrexec.rs`) makes the connection, contexts, free lists and about 45 buffers once and writes only changed words. The
part in the reader fell from 17-18 ms to 5-8 ms (the job itself: median 3.6 ms). Over 100 frames were right (screenshots).
- **The GPU writes three of the prepared buffers** (0x8000020000, 21000, 22000: tail pointers and region data). The session finds them by reading back after
  the first three frames and writes them whole before each kick.
- The guest's frame goes through a ring of four regions that stay mapped (`guest_tex::RING`).
- Fence times are now the kernel's (`SYNC_IOC_FILE_INFO`), not this thread's wake-up.
- **Both runs ended at the 5 ms rule.** `shadow118`: frame 2, 6.0 ms by this thread's clock (cause open: late wake-up or slow GPU). `shadow119`: after more than
  100 frames, by the kernel's clock; the exact value was not logged (it is now). Each job did finish. Of the first 100 frames of `shadow119` the slowest took
  2.6 ms. Likely cause, not proven: our job waits behind Vulkan's on the shared GPU. `PHONE-STOP` is written; the user decides about the limit.

**Vulkan no longer draws the display's pass: `shadow120`, `SMELT_ALONE=1`** (default in `screen.sh`; more than 600 frames by Smelt alone, 7 missed for want of a job, no
hang). After 30 good frames in a row Vulkan is no longer given the display pass's draw; a frame
Smelt misses gives it back at once and is counted. It needs the second iDroid patch (local commit, `offload-Smelt-can-draw-a-pass-alone.patch`). Also new: the
kicker has its own lock, and nothing is prepared once the screen mode is off (it slowed Vulkan before).

Frames a second did not rise much yet (25-43 while swiping): the commit still waits for the executor, 7.7 ms median, of which the texture copy is 6.5 ms.
Other suspects, not measured: the linear buffer without compression, sharing the GPU, and the phone at 17 % without power.

The user removed the 5 ms rule for the screen mode (PHONE-RUNS "Changed rules"): a late frame is logged, 50 ms or no fence in 300 ms is a hang. **The limit on the
frame rate is our own path:** gpu-host's `swaps: ... copy` line (from a present to its picture) is about 26 ms with Smelt and 1.6 ms with Vulkan alone (`shadow111`, up to 120
frames a second). Known parts: the texture copy 6.8 ms and preparing 6.3 ms, both while the commit waits, then 5 ms in the reader; the rest is not found yet. The cause of the
7 missed frames is open too (no job queued: the executor was busy or no region of the ring was free).

In work by helper agents (2026-12-22 05:25), each in its own worktree: the frame without a copy, the job kept between frames, a linear/compressed measurement, and
a plan for iOS's own passes.

`shadow121`: full optimisation (`dev-fast` is now opt-level 3) and our two threads on the fast CPUs (`platform/src/cpu.rs`) changed almost nothing (about 24 ms, was 26).
So the time is waiting and memory work, or the CPU's clock staying low between frames (not measured), not slow code.

**The frame is not in shared memory** (helper agent, from source): displayPresent samples a private, vendor-compressed Vulkan image; the memfd pages are stale. The 6.5 ms
"read" is a GPU copy, a wait for it, and a CPU copy. In work: the image-to-buffer copy recorded in the frame's own command buffer, so the commit does not wait.
The screen's own compressed layout (0x53a000 bytes) is not the Vulkan one we decoded; it needs a capture with an AHardwareBuffer. Plan for iOS's passes: `UI-PASSES-PLAN.md`.

### No more waiting: `shadow122` (2026-12-22 05:51). 39-83 frames a second while swiping, was 23-44

- **The commit waits for nobody.** The display pass's own command buffer copies the frame it samples into a linear Shared buffer (iDroid patch
  `offload-the-frame-Smelt-samples-comes-with-the-command-b.patch`, `offload::Late`); `guest_tex::fill_late` copies it into the ring after Vulkan's fence.
- **Each pass has a slot** (`screen::expect` at `endEncoding`, `queue` from the executor, `presented`, `draw`), so frames overlap. `endEncoding` waits up to
  5 ms for a busy executor: before, such frames were dropped, the likely cause of the 7 missed ones. None was missed in 1453 frames.
- **The job is kept between frames** (`Ios::kept`, `ReplayKicker::kick_screen`): only the image entry changes. `SMELT_SCREEN_REUSE=0` turns it off.
- gpu-host's `copy` is 3.6 ms (was 24; Vulkan alone 1.6). It now ends before our draw. The reader's part comes after it, mean: Vulkan's fence 2.3 ms, our copy 1.1, our draw 2.3.
- Left to win here: the CPU copy (dma-buf instead of the Shared buffer).

- **Compared with Vulkan alone** (Smelt off, `lin1`, the same morning, same phone state, swipes from the phone's own loop and not from adb, so not exact): median of the busy
  seconds 60 with Smelt, 62-65 with Vulkan alone. The linear screen buffer costs nothing measurable.
- **Both drivers can hold one picture** (`memq1`, `EXTERNAL-MEMORY.md` row 3): AHardwareBuffers in rows, for BGRA8, RGBA8 and RGBA16F, with every use iOS needs.

- **STOPPED at `shadow125` (06:55): a real hang; the cause is found and fixed offline, not run again yet.** The draw's state block lay at 0x80_032c_5140, under the base's unused
  readback buffer (0x80_0300_1000 + 0x55_0000), and the session silently left that page out, so the GPU read zeros (that the page was lost is certain, that it caused the hang is
  inferred). In every run before, the block lay below 0x80_0300_0000: luck. Now the base's own buffers go where the vendor has nothing (`iosgpu::clear_of`), a job with a page that has
  no place is refused (`draw::job::lost`), a refused import ends Smelt for the process, and there is one session a process. **Libraries built before 2026-12-22 07:00 have the fault.**
  The import itself (6.16, error 3) failed because a dma-buf must be mapped at its whole length. `pvr/sh/run_importq.sh` tries that alone, with no submit.

### The afternoon's runs (2026-12-22 16:20-16:45): newest state

- **Our compiler, 20:30: 30.0 % of the binds (40,639 of 135,490), 28,661 of them blended**, on main since 964a665. Every shape is one that `learn4` or `learn5` predicted blind and got right. A general
  rule for blending failed twice (`learn5`, `learn6`), so shapes go in one by one. None of these programs has run on the GPU; branch `own-gpu` is to put them into the UI path beside Vulkan.
- **CORRECTION, 17:15: every drawable share of our compiler given before this line (18.0, 18.2, 25.6 %) is wrong.** The census did not look at the blend state, and most binds it called drawable blend
  (premultiplied over), which changes the program. Counted right, of 135,490 binds: main 0.3 %, `learn-next` 8.1 % (10,955; colour x block, unblended). Colour 0 of all binds: no blending 55,139,
  premultiplied over 54,600, not written 23,776. Even the 8.1 % assumes that iOS's masked extra targets leave the program unchanged; `learn5` tests that and the blended programs.
- `importq1`: a dma-buf mapped at its whole length is accepted, a shorter one gives error 3 (shadow125's refusal). `capshare2`: 12/12. `learn3`: compute model 104/104 blind; **rule 3f09654 failed
  its blind test (`f_p1v_k`), so `learn` is not merged and the drawable share stays 18.2 %.**
- `learn4` (branch `learn-next`, not merged): 3f09654 is confirmed blind without blending (9 of 9), and **blending changes the program itself** (1 of 13 right). The census share (18.2 %) may count
  blended pipelines as drawable; it is being recounted. The branch also fixes a wrong start word for no_perspective coordinates (nothing on main draws with it).
- **The hang of shadow125 did not come back** in four screen runs (shadow126-129) with library 0fcfb8b1.
- **The frame without a copy works since `shadow131`:** Vulkan's buffer must be mapped GPU cached (0x303), as the vendor's driver maps all 32 it imports in the captures. With 0x3 every screenshot was
  black (`shadow127`, `shadow128`; libraries before 38c16f95). In `shadow131` 3 of 3 screenshots show iOS and our green mark; the copy fell from 1.1 to 0.2 ms, our draw to 1.4 ms a frame.
  `shadow132` did the same with Vulkan's draw left out (`ALONE=1`): 893 frames, 4 of 4 screenshots right. `tools/screen.sh` uses this path by default now. A count of frames says nothing about the
  picture: always look at
  the screenshots. The phone must be unlocked (`shadow130` ran behind the lock screen); the scripts check it now.
- **iOS's own UI passes come out equal to Vulkan's, every pixel: `ui3` 6 of 6, `ui4` 10 of 10, `ui5` 15 of 15, `ui7` 3 of 3, `ui8` 6 of 6**, none blank (shadow mode; up to the full screen, 780x1740 with 83,288 colours, three targets, 3 draws; many load the earlier picture, which needs
  `reload2.bin` beside pm4's files: `LOAD=1 tools/ui.sh NAME SECONDS MAX`, library `uirun/`). Two faults on the way: colour 0 lies at tile word 2 in iOS's programs (`ui1`), and the buffers must be read
  after the pass's commit, not at endEncoding (`ui2`). Of 17,035 recorded passes the code accepts 26 %; the largest reasons for the rest are in UI-PASSES-PLAN.md (mip levels 7,902 passes; passes the
  hook does not hand over; over 1000 triangles).

### A pass can be dropped without an error (all3, 2026-12-23): solved for UI passes
The fence comes in time, no pixel is touched: the table the GPU writes a pass's scissors into held 16, whatever the pass had. UI passes now get the vendor's room for it (`kickopts::scissors_end`; UI-PASSES-PLAN.md, "Dropped passes").
**The screen path has no such guard:** `Session::new` in `pvrexec.rs` still has the table for 16, and nothing there counts the changes of a display pass. A dropped pass looks like success to a fence:
only the picture tells, so compare it (`ui_replay --compare`).

### Who works on what (2026-12-22 21:05)

- **`ui9`, 24 of 24 EQUAL: iOS's whole home screen in one pass (81 draws, 250 triangles, 90,371 colours, glass effects, mipmapped textures).** Grabs work for good now, 43 of 43: a grab reads only the scratch
  draw's own kick and what the draw reaches (before, 64 MiB went to the oldest mappings first, and grabs stopped working as the process aged). 52 frames a second meanwhile. Of 24,000 passes the hook
  handed over, 2,383 were refused: format 542 1,978, (80,105,80) 240, 204 155. The hook still hands over only part of iOS's passes. Branch `grab-cache` goes on: compiles kept on disk.
- Textures of several levels work (`mips1`, 2 of 2 EQUAL; layout measured by `capui1`, `pvr/UICAP-NOTES.md` 6-11): iDroid's hook copies all levels (patch in iDroid's `gpu/patches/reims-vgpu`, local).
  Passes that draw into a level work too (`mips2`, 10 of 10; feature `levels`, second iDroid patch): by the census up to 66 % of iOS's passes are accepted. Shared Android buffers cannot hold levels.
- iOS's textures in shared memory (`SMELT_SHARED_IMAGES=1`) look right and cost no frame rate (`shimg1`).
- Branch `ui-session`: one GPU session for all UI jobs, several on their way. iOS asks for 456 to 661 passes a second; today each job sets up everything anew.
- Branch `ui-half`: RGBA16F as colour 0, then `capui2`.
- Branch `ui-turn`: iDroid's half of drawing into iOS's own image (diffs in `$PVRSP/hybrid/turn/`, never in iDroid's tree). Drawing there needs the user's yes.
- **A program of our own compiler ran in one of iOS's passes (`own1`, `SMELT_UI_OWN=1`), EQUAL.** It is the constant-colour form of `fixed_frag_lph_cph`, word for word the vendor's, so it shows the way in (entry,
  start, iterators, placing, tile word 2), not our arithmetic. `learn7` settled the tile word (116 of 116, no bit masked). Branch `own-gpu2`: the tile word in the compiler, then programs with data.
- Phone runs: the phone must be unlocked; iDroid's "update available" window is put off by `tools/ui.sh`. **iDroid must not be updated**: that replaces our library, and Smelt is written against this version.

### iOS's own UI passes, ready for a first run (2026-12-22 07:40, before its first run)

`SMELT_UI=1` in shadow mode (`platform/src/uilive.rs`, `uipass.rs`, feature `ui`): Vulkan draws as always, Smelt draws the same pass into its own memory after it, and the pictures are
compared. Any pipeline: push blocks from metal2vulkan's own description (`pushbind.rs`), up to 90 draws a pass (`smelt-cmd` `multi.rs`), real index and vertex buffers. Offline: 149 recorded
passes with 1,249 draws read back like their recordings; pixels were never compared. Upper bound of what it takes: 37 % of iOS's CLEAR passes, and with `SMELT_UI_LOAD=1` about 12 % more
passes. `uipass::check` follows every address of a finished job and refuses it before the submit (it does not see addresses inside USC code).
- First run: `SMELT_HYBRID=shadow SMELT_UI=1 SMELT_UI_MAX=1`, library `$PVRSP/hybrid/shadow1/ui-lib` (`FEATURES=vulkan,ui sh tools/ab.sh DIR`). Log: `smelt-hybrid: ui:` ... `EQUAL` / `DIFFERENT`.
- **Tests now need the feature `ui` too:** `cargo test --offline --features hybrid,ui` (iDroid's record has more fields since its last patch).
- Waiting for the user's yes on the phone, in this order: `pvr/sh/run_importq.sh` (no submit), capshare2 (12 vendor draws), learn3 (compile only), the corrected screen run, the first UI pass.
- Own compiler: `learn` (branch, not merged) has one rule that would lift the drawable share from 18.2 to 25.6 %; it is not at the decoding rule's level until learn3 confirms it.

Next: (1) route 3 of `EXTERNAL-MEMORY.md`: iOS's textures on AHardwareBuffers, and first the frame's copy into an exported buffer (no CPU copy); (2) the generic push binder (`pushbind`) and the compiler's learning loop (`learn`);
(3) the general push layout, so `fixed_vert_lph_spc` + `fixed_frag_lph_cph` (most passes) can run. Only when
Smelt draws those does Vulkan's work go away; until then this cannot be faster than Vulkan. Scripts in `$PVRSP/hybrid/shadow1/tools/`: `screen.sh NAME SECONDS
MARK` (`SWIPE=0` leaves the phone to the person, `ALONE=0` keeps Vulkan's draw), `sstat.py NAME`, `go.sh` (shadow), `motion.sh` (shadow while swiping),
`replace.sh`, `free.sh`, `stat.py`, `png.py`, `ab.sh` / `abrel.sh` (builds). Each takes the lock and cleans up. Unproven leads: a c0-alone CLEAR goes through
`passes::ios_pass` (3-target layout) in `hybrid.rs`; the scratch draw and the hook may wait for each other on one completion thread.

### Direction (the user, 2026-12-22)

The goal is a full driver, not a tool that patches one draw at a time: all of iOS's Metal work on our own compiler (`compiler/`) and our own
command builder, with no Vulkan. Shaders become ours too (today the PowerVR vendor compiler makes them through the scratch draw). Steps, each
useful on its own:
1. The submitted job as files (`SMELT_KICK_DUMP`), compared with working pm4 on the Mac.
2. Several settings tried per iOS boot, and the vendor compiles kept on disk.
3. Commands built from the job instead of patched into pm4.
4. Our compiler, first on one shader pair (displayPresent), checked word for word against the vendor's.
5. A loop that replays recorded frames and reports the share of passes that match exactly; that number is the progress measure.

**Tests, 2026-12-31, evening (that commit, iDroid `4c1663d9` with the edits in `landing/instead`):** 0 failed: with every feature 441, every 419, planes, noturn and hybrid too; the new test fails with the check taken out. kmd, smelt-cmd and compiler were not run again: nothing of theirs changed.
**Moved off the Mac, on the user's word:** `landing/{trace,own,origin,commit,orig,flush}`, `hybrid/sources/piece2` and what was in `shadow1/backup-lib`, to the external disk `Backup`, folder `Smelt-arsiv` (the only copy; `BENIOKU.txt` there says how to bring them back).
