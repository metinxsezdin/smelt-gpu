#!/bin/sh
# ALU capture batch (ISA-ALU-NOTES.md). NOT RUN YET. Run from anywhere on the computer with adb and the phone attached.
# Vendor compiler only: our GLSL -> glslc -> SPIR-V -> vendor Vulkan driver on the phone (comp.c + passive libdumpsmall.so).
# No patched code is submitted. Each shader is compiled and dispatched once (32 workgroups of 32, 4 KiB buffer).
# Results (vendor code dumps) go to $OUT, which defaults to the scratchpad (vendor bytes stay out of the repository).
# Needs: adb, python3, NDK (NDK=/path/to/ndk if it is not found automatically).
set -e
T=$(cd "$(dirname "$0")" && pwd); P=$(dirname "$T")
SP=${PVR_SCRATCH:-/private/tmp/claude-501/-Users-ecemnurerdem-idroid-pixel10-handover/cf5b4eb4-a271-5f19-9395-1b0e6aa8c7ec/scratchpad}
OUT=${OUT:-$SP/alu}
R=/data/local/tmp/pvralu                      # own directory on the phone, removed at the end
export MSYS_NO_PATHCONV=1
NDK=${NDK:-$(ls -d ~/Library/Android/sdk/ndk/* ~/Android/Sdk/ndk/* ~/Android/sdk/ndk/* C:/Android/sdk/ndk/* 2>/dev/null | tail -1)}
B=$(ls -d "$NDK"/toolchains/llvm/prebuilt/*/bin | head -1)
CC=$B/aarch64-linux-android33-clang; [ -f "$CC" ] || CC=$CC.cmd
export GLSLC=${GLSLC:-$(ls "$NDK"/shader-tools/*/glslc* | head -1)}

# 0. nothing else may be using the GPU through our test kernels
n=$(adb shell 'ps -A -o NAME | grep -c ^libikernel' | tr -d '\r')
[ "$n" = 0 ] || { echo "libikernel processes running ($n): stop"; exit 9; }

# 1. build and generate (SPIR-V validated by alu_gen.py; stops on any failure)
mkdir -p "$OUT/build"
"$CC" -O2 -o "$OUT/build/comp" "$P/comp.c" -lvulkan
"$CC" -shared -fPIC -O2 -o "$OUT/build/libdumpsmall.so" "$P/dumpsmall.c"
rm -rf "$OUT/spv" && python3 "$T/alu_gen.py" "$OUT/spv"

# 2. run on the phone
adb shell "rm -rf $R; mkdir -p $R/out"
trap 'adb shell "rm -rf '"$R"'"' EXIT        # the phone directory goes away even if a step fails
adb push "$OUT/spv" "$OUT/build/comp" "$OUT/build/libdumpsmall.so" "$R/" >/dev/null
adb shell "cd $R; chmod 755 comp; for s in spv/*.spv; do n=\$(basename \$s .spv); \
  [ \$(ps -A -o NAME | grep -c ^libikernel) = 0 ] || exit 9; \
  PVRDUMP=out/\$n.bin LD_PRELOAD=\$PWD/libdumpsmall.so timeout 20 ./comp \$s 2>&1 | grep -E 'RESULT|FAIL' | sed \"s/^/\$n /\"; done > out/results.txt"
rm -rf "$OUT/out" && adb pull "$R/out" "$OUT/out" >/dev/null

# 3. clean the phone
adb shell "rm -rf $R"; trap - EXIT

# 4. analyse
grep -c RESULT "$OUT/out/results.txt" || true; grep FAIL "$OUT/out/results.txt" || true
python3 "$T/alu_ana.py" "$OUT/out" "$OUT/spv/spec.json" | tee "$OUT/analysis.txt"
