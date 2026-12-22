# The compiler's test suite, repeatable from the worktree. tests/shaders.rs and Cargo.toml use paths relative to compiler/
# (../../idroid-build), which do not exist next to a worktree: so compiler/ is copied to a folder that has the links beside it.
R=${1:?worktree}; W=${2:?own work folder}; T=${3:?target folder}
mkdir -p "$W/cp"; ln -sfn /Users/ecemnurerdem/idroid-build "$W/idroid-build"
rsync -a --delete "$R/compiler/" "$W/cp/compiler/"; for d in pvr smelt platform; do ln -sfn "$R/$d" "$W/cp/$d"; done
. /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/env.sh
export PATH=$HOME/.rustup/toolchains/nightly-2026-11-03-aarch64-apple-darwin/bin:$PATH PYTHONDONTWRITEBYTECODE=1
export SMELT_CAP2=$PVRSP/cap2 SMELT_VERTCAP=$PVRSP CARGO_TARGET_DIR=$T
cargo test --offline -j 4 --no-fail-fast --manifest-path "$W/cp/compiler/Cargo.toml" 2>&1
