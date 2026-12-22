#!/bin/sh
# read.sh CAPDIR... [NAME...] [-v] [-q]: compares capture packages (jobs.txt, out/) with what smelt-cmd builds today; see src/main.rs.
# Builds offline into $PVRSP/ct-capshare-read (some MB; delete it when done).
: "${PVRSP:=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17}"; export PVRSP
PATH=$HOME/.rustup/toolchains/nightly-2026-11-03-aarch64-apple-darwin/bin:$PATH
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PVRSP/ct-capshare-read}"
exec cargo run -q --release --offline -j 3 --manifest-path "$(dirname "$0")/Cargo.toml" -- "$@"
