#!/bin/sh
# Run every entry point of metal2vulkan's .ll fixtures through smelt-shaderc and count how many go
# through; prints the most common refusals. Usage: tools/census.sh [OUTDIR] (needs clang, cargo).
set -e
cd "$(dirname "$0")/.."
F=../../idroid-build/iDroid/work/src/metal2vulkan/crates/metal2vulkan-validation/fixtures/public
O=${1:-target/census}; mkdir -p "$O"; : > "$O/out.txt"
command -v cargo >/dev/null || PATH="$HOME/.rustup/toolchains/nightly-2026-11-03-aarch64-apple-darwin/bin:$PATH"
cargo build --offline -q
for f in $F/*.ll $F/engine/*.ll; do
  case $f in *.air.ll) continue;; esac
  n=$(basename "$f" .ll)
  clang -c -emit-llvm -x ir -Wno-override-module "$f" -o "$O/$n.bc" 2>/dev/null || { echo "$n: assembly failed" >> "$O/out.txt"; continue; }
  for e in $(grep "^define" "$f" | sed 's/.*@\([A-Za-z0-9_.]*\)(.*/\1/'); do
    grep -q "ptr @$e," "$f" || continue
    if target/debug/smelt-shaderc "$O/$n.bc" "$e" >/dev/null 2>"$O/err"; then echo "$n:$e OK" >> "$O/out.txt"
    else echo "$n:$e $(head -1 "$O/err")" >> "$O/out.txt"; fi
  done
done
echo "entry points: $(wc -l < "$O/out.txt"), through: $(grep -c ' OK$' "$O/out.txt")"
sed 's/^[^ ]* //; s/: `.*//' "$O/out.txt" | cut -c1-90 | sort | uniq -c | sort -rn | head -15
