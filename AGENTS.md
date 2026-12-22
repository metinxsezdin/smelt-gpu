# Rules for coding agents in this repository (Smelt)

Read `HANDOVER.md` first (section 1a is the current state), then `PHONE-RUNS.md` and the newest entries of `INTEGRATION-NOTES.md`.
The user writes Turkish; answer in short, plain Turkish.

## Safety (never break these)
- Phone: Pixel 10 Pro, `export ANDROID_SERIAL=172.19.5.82:5555` (Wi-Fi adb; large pulls can stall — USB is safer).
- Never kill processes by name (no `pkill`, `killall`, `am force-stop` by pattern). Only exact PIDs you started yourself.
- Before any phone run: iOS must be off (`adb shell 'ps -A | grep -c libikernel'` prints 0), take the lock
  `/Users/ecemnurerdem/idroid-build/phonelock.sh take <name> 30`, move `/Users/ecemnurerdem/idroid-build/PHONE-STOP` aside only for the run,
  put it back right after, `phonelock.sh release <name>`. Stop on any hang, reboot or "device offline".
- Standing yes from the user: prepared iOS-off capture packages (`python3 pvr/sh/runcap.py <dir> --phone /data/local/tmp/smelt<name>`), after
  reading the package's README.txt and jobs.txt.
- Standing yes from the user (2026-12-22): our own GPU submits in shadow mode, with the library install and iOS start such a run needs.
  Stop and tell the user on any hang, reboot or lost adb; do not run again before they answer.
- Needs an explicit yes from the user each time: replace mode.
- iOS-on runs use `$PVRSP/hybrid/shadow1/` (`install.sh`, then the user boots iOS and uses it, `collect.sh`, the user shuts iOS down,
  `rollback.sh`). Rollback must report sha 5eb6f4ad… ; never touch `shadow1/backup/`.
- No downloads, no `rustup`, no package installs without asking (metered internet).
- Never put vendor program listings, captures, iOS recordings, iOS shaders or SPIR-V, keys or passwords into git.
- The signing key and its password live outside this repo; never copy them anywhere.
- iDroid source (`/Users/ecemnurerdem/idroid-build/iDroid`, branches `smelt-hybrid`, `smelt-hybrid-v010`): local only, never push, never
  `cargo fmt` its sources; changes there go in as reims patches (`gpu/patches/reims-vgpu` + `series`).
- Do not run `.sh` files from the scratchpad without reading them first.

## Decoding rule (never guess an encoding)
- A field counts as decoded only when seen with 3 or more values and explained by all captures.
- 1-bit fields: decoded when both values were captured, changing the setting flips exactly that bit and nothing else, on every capture.
- Anything else becomes a named refusal in code, not a guess.

## Work habits
- Commit only your own files with explicit `git add <files>` (never `-a`), `git pull --rebase -q --autostash`, then push to main.
- Toolchain: `export PATH=$HOME/.rustup/toolchains/nightly-2026-11-03-aarch64-apple-darwin/bin:$PATH`;
  data: `. /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/env.sh` (sets `$PVRSP`). NDK: `~/Android/sdk/ndk/29.0.14206865`.
- Tests: `cargo test --offline --features hybrid` in `platform/`, `cargo test --offline` in `smelt/smelt-cmd`; use a temporary
  `CARGO_TARGET_DIR` under `$PVRSP` and delete it after (disk is limited).
- Android library build: in `platform/hybrid-lib`,
  `cargo rustc --release --target aarch64-linux-android --lib --features vulkan -- -C link-arg=-Wl,-soname,libreims_vgpu.so`,
  then NDK `llvm-strip`; put it in `$PVRSP/hybrid/shadow1/libreims_vgpu.so` (old one into `shadow1/backup-lib/`) and update `SHA256SUMS`.
- Add a dated entry to `PHONE-RUNS.md` for every phone run.
