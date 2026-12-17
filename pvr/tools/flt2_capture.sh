#!/bin/sh
# flt2 batch (pvr/FLOW-NOTES.md): copy of flt_capture.sh. Changes: own phone folder per OUT, lock wait 90 min, PHONE-STOP
# created on reboot / timeout / adb loss, prebuilt comp_flt reused, no batch-5 analysis at the end, then the fragment jobs
# (sh/runcap.py) of FRAG= under the same lock. Vendor driver only: our GLSL ->
# glslc -> SPIR-V -> vendor Vulkan on the phone (patched COPY of comp.c + passive dump library). Nothing of ours is submitted.
# Standalone, no interaction, resumable: a shader with OUT/out/NAME.ok is skipped, so rerunning continues after the last
# good run. The `timeout 20` runs on the phone (toybox), not on the Mac. Stops at the first error (exit 1) and names it. iOS must be off.
#   sh pvr/tools/flt_capture.sh            main list (order.txt, 60 runs)
#   OPTIONAL=1 sh pvr/tools/flt_capture.sh main list, then the optional list (order_optional.txt, 47 runs)
#   STRICT=1   also stop on a numeric mismatch (default: log it, it is a finding, not a danger)
# Inputs (made offline by flt_gen.py, NOT regenerated here so the predictions stay fixed): OUT/spv. Outputs: OUT/out.
set -u
T=$(cd "$(dirname "$0")" && pwd); P=$(dirname "$T")
SP=${PVR_SCRATCH:-/private/tmp/claude-501/-Users-ecemnurerdem-idroid-pixel10-handover/cf5b4eb4-a271-5f19-9395-1b0e6aa8c7ec/scratchpad}
OUT=${OUT:?set OUT}; R=/data/local/tmp/pvrflt2_$(basename "$OUT")
NDK=${NDK:-$HOME/Android/sdk/ndk/29.0.14206865}
CC=$(ls -d "$NDK"/toolchains/llvm/prebuilt/*/bin | head -1)/aarch64-linux-android33-clang
LOG=$OUT/out/runlog.txt
export ANDROID_SERIAL=${ANDROID_SERIAL:-172.19.5.82:5555}
LOCK=/Users/ecemnurerdem/idroid-build/phone.lock; STOPF=/Users/ecemnurerdem/idroid-build/PHONE-STOP
# one phone user at a time (PHONE-RUNS standing approval): wait up to 60 min, never remove another's lock
w=0; until mkdir "$LOCK" 2>/dev/null; do [ $w -ge 5400 ] && { echo "STOP: lock busy for 90 min"; exit 1; }; sleep 30; w=$((w + 30)); done
echo "flt2_capture.sh pid $$ $(date) OUT=$OUT" > "$LOCK/owner"
trap 'rm -f "$LOCK/owner"; rmdir "$LOCK" 2>/dev/null' EXIT
die() { echo "STOP: $*" | tee -a "$LOG"; adb shell "rm -rf $R" </dev/null >/dev/null 2>&1; exit 1; }
hard() { touch "$STOPF"; die "$* (PHONE-STOP created)"; }
up() { adb shell cat /proc/uptime </dev/null | tr -d '\r' | cut -d' ' -f1; }
ios() { adb shell 'ps -A -o NAME | grep -c ^libikernel' </dev/null | tr -d '\r'; }

mkdir -p "$OUT/out" "$OUT/build"
[ -f "$OUT/spv/order.txt" ] || { echo "STOP: $OUT/spv missing (run flt_gen.py offline first)"; exit 1; }
h=$(shasum -a 256 "$OUT/spv/predictions.json" | cut -d' ' -f1)
[ "$h" = "$(cat "$OUT/spv/predictions.sha256")" ] || { echo "STOP: predictions.json changed after registration"; exit 1; }
adb get-state >/dev/null 2>&1 || { echo "STOP: no phone on adb"; exit 1; }
[ -e "$STOPF" ] && { echo "STOP: PHONE-STOP exists"; exit 1; }

# 0. iOS off
n=$(ios); [ "$n" = 0 ] || die "libikernel processes running ($n)"

# 1. build (once): patched copy of comp.c (the repository file is not touched), the two unchanged dump libraries
[ -x "$OUT/build/comp_flt" ] || { mkdir -p "$OUT/build"; cp "$SP/flt/build/comp_flt" "$SP/flt/build/libdumpsmall.so" "$SP/flt/build/libdump.so" "$OUT/build/" 2>/dev/null; }
if [ ! -x "$OUT/build/comp_flt" ]; then
  python3 "$T/flt_gen.py" --patch-comp "$P/comp.c" "$OUT/build/comp_flt.c" || die "comp patch"
  "$CC" -O2 -o "$OUT/build/comp_flt" "$OUT/build/comp_flt.c" -lvulkan || die "build comp"
  "$CC" -shared -fPIC -O2 -o "$OUT/build/libdumpsmall.so" "$P/dumpsmall.c" || die "build dumpsmall"
  "$CC" -shared -fPIC -O2 -o "$OUT/build/libdump.so" "$P/dumplib.c" || die "build dumplib"
fi

# 2. push (idempotent)
adb shell "mkdir -p $R/out" || die "mkdir"
adb push "$OUT/spv" "$OUT/build/comp_flt" "$OUT/build/libdumpsmall.so" "$OUT/build/libdump.so" "$R/" >/dev/null || die "push"
adb shell "chmod 755 $R/comp_flt" || die chmod

LIST=$(cat "$OUT/spv/order.txt"); [ "${OPTIONAL:-0}" = 1 ] && LIST="$LIST $(cat "$OUT/spv/order_optional.txt")"
last=0; done_=0
for n in $LIST; do
  [ -f "$OUT/out/$n.ok" ] && continue
  [ -e "$STOPF" ] && die "$n: PHONE-STOP exists"
  fr=$(df -k "$OUT/out" | awk 'NR==2{print $4}'); [ "$fr" -gt 5242880 ] || die "$n: less than 5 GB free on the Mac"
  c=$(ios); [ "$c" = 0 ] || die "$n: libikernel running ($c)"
  lib=libdumpsmall.so; grep -q "\"name\": \"$n\"" "$OUT/spv/spec.json" && python3 -c "
import json,sys; s=[x for x in json.load(open('$OUT/spv/spec.json')) if x['name']=='$n'][0]; sys.exit(0 if s['dump']=='lib' else 1)" && lib=libdump.so
  u0=$(up); awk "BEGIN{exit !($u0 >= $last)}" || hard "$n: uptime went down ($last -> $u0): reboot"
  o=$(adb shell "cd $R && PVRDUMP=out/$n.bin PVRBUF=out/$n.res LD_PRELOAD=$R/$lib timeout 20 ./comp_flt spv/$n.spv >out/$n.txt 2>/dev/null; e=\$?; grep -E 'RESULT|FAIL' out/$n.txt; rm -f out/$n.txt; echo EXIT=\$e" </dev/null | tr -d '\r')
  u1=$(up); last=$u1
  ex=$(echo "$o" | sed -n 's/^EXIT=//p'); [ -n "$ex" ] || hard "$n: adb lost ($o)"
  [ "$ex" -ge 124 ] && hard "$n: timeout or signal ($o) uptime $u0 $u1"
  echo "$o" | grep -q -- '-4' && echo "$o" | grep -q FAIL && hard "$n: device lost? ($o)"
  if [ "$ex" != 0 ] || echo "$o" | grep -q FAIL || ! echo "$o" | grep -q RESULT; then
    echo "$n DATA (not a stop, PHONE-RUNS changed rules): $o" | tee -a "$LOG"; adb pull "$R/out/$n.bin" "$R/out/$n.res" "$OUT/out/" </dev/null >/dev/null 2>&1; touch "$OUT/out/$n.ok"; continue; fi
  adb pull "$R/out/$n.bin" "$R/out/$n.res" "$OUT/out/" </dev/null >/dev/null || die "$n: pull"
  [ -s "$OUT/out/$n.bin" ] && [ -s "$OUT/out/$n.res" ] || die "$n: empty dump or result"
  adb shell "rm -f $R/out/$n.bin $R/out/$n.res" </dev/null
  chk=$(python3 "$T/flt_ana.py" --check "$OUT/out/$n.res" "$OUT/spv/$n.exp"); rc=$?
  echo "$n uptime $u0 $u1 lib $lib $(echo "$o" | grep RESULT) | $chk" | tee -a "$LOG"
  [ $rc = 4 ] && echo "$n: result unreadable (data)" | tee -a "$LOG"
  [ $rc = 3 ] && [ "${STRICT:-0}" = 1 ] && die "$n: numeric mismatch (STRICT)"
  [ -e "$STOPF" ] && die "after $n: PHONE-STOP exists"
  touch "$OUT/out/$n.ok"; done_=$((done_ + 1))
done
adb shell "rm -rf $R" </dev/null
echo "batch complete: $done_ new runs this time" | tee -a "$LOG"
if [ -n "${FRAG:-}" ]; then
  [ -e "$STOPF" ] && { echo "STOP: PHONE-STOP exists"; exit 1; }
  python3 "$P/sh/runcap.py" "$FRAG" --phone /data/local/tmp/pvrflt2_$(basename "$FRAG") || { tail -3 "$FRAG/runs.txt" | grep -qE "rebooted|timeout or signal|DEVICE_LOST|does not answer" && touch "$STOPF"; echo "STOP: fragment runs stopped (see $FRAG/runs.txt)"; exit 1; }
fi
