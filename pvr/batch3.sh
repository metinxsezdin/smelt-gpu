#!/bin/sh
# Batch 3 capture: build, push, run on the phone, pull, analyse. Run from pvr/ on the computer with adb.
# Needs: adb, python3, NDK (set NDK=/path/to/ndk if it is not in ~/Library/Android/sdk/ndk, ~/Android/sdk/ndk or C:/Android/sdk/ndk).
# On Windows run it from Git Bash.
set -e
cd "$(dirname "$0")"
export MSYS_NO_PATHCONV=1   # Git Bash on Windows: do not rewrite /data/... paths
NDK=${NDK:-$(ls -d ~/Library/Android/sdk/ndk/* ~/Android/sdk/ndk/* C:/Android/sdk/ndk/* 2>/dev/null | tail -1)}
B=$(ls -d "$NDK"/toolchains/llvm/prebuilt/*/bin | head -1)
CC=$B/aarch64-linux-android33-clang; [ -f "$CC" ] || CC=$CC.cmd
export GLSLC=${GLSLC:-$(ls "$NDK"/shader-tools/*/glslc* | head -1)}
mkdir -p build && "$CC" -O2 -o build/comp comp.c -lvulkan && "$CC" -shared -fPIC -O2 -o build/libdumpsmall.so dumpsmall.c
rm -rf spv3 out3 && python3 tools/gen3.py spv3
adb shell 'rm -rf /data/local/tmp/pvrt; mkdir -p /data/local/tmp/pvrt/out'
adb push spv3 build/comp build/libdumpsmall.so /data/local/tmp/pvrt/
adb shell 'cd /data/local/tmp/pvrt; chmod 755 comp; for s in spv3/*.spv; do n=$(basename $s .spv); PVRDUMP=out/$n.bin LD_PRELOAD=$PWD/libdumpsmall.so ./comp $s 2>&1 | grep -E "RESULT|FAIL" | sed "s/^/$n /"; done > out/results.txt'
adb pull /data/local/tmp/pvrt/out out3
python3 tools/ana3.py out3 | tee out3/analysis.txt
