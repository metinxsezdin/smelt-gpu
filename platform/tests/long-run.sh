#!/bin/sh
# long-run.sh every|hybrid LOG: the tests over the phone's recordings with every recording there is, not only those of recorded-dumps.txt; through the build queue. It names the ones that are
# not on the list ("vert NAME", "tiles NAME" in LOG): once it is green, these lines go onto the list by a commit.
cd "$(dirname "$0")/.." || exit 1
case $1 in every) F=hybrid,ui,levels,turn,half,planes,depth,astc,landing ;; hybrid) F=hybrid ;; *) echo "long-run.sh every|hybrid LOG"; exit 2 ;; esac
LOG=${2:?long-run.sh every|hybrid LOG}
SMELT_DUMPS=all cargo test --offline -j 3 --no-fail-fast --features $F --lib -- --show-output uivert:: most_tiles_drawn census_over_scratchpad_dumps > "$LOG" 2>&1
r=$?
grep -E '^test result|FAILED|^error|^RECORDINGS|^(vert|tiles) ' "$LOG"
exit $r
