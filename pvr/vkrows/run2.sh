#!/bin/sh
# run.sh: vkrows --second once; iOS off, the phone locked and dark; only Vulkan's submits, at most 399. README.txt has the bars. Made after vkrows'.
. /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/env.sh; T=$PVRSP/hybrid/shadow1/tools; export PVRSP ANYLOCK=1 ANDROID_SERIAL=${ANDROID_SERIAL:-$(sh $PVRSP/hybrid/shadow1/tools/run/serial.sh)}
[ -n "$PHONE_SINGLE" ] || { export PHONE_SINGLE=1; exec /usr/bin/lockf -k "$PVRSP/locks/phone.run" sh "$0" "$@"; }
B=/Users/ecemnurerdem/idroid-build; D=$PVRSP/vkrows2; O=$D/out; P=/data/local/tmp/smelt-vkrows2
[ ! -e $O ] || { echo "NOT RUN: it ran before"; exit 1; }
(cd $D && shasum -a 256 -c SHA256SUMS >/dev/null) || { echo "NOT RUN: a frozen file changed"; exit 1; }
pre=$(sh $T/run/pre.sh) || { echo "$pre"; echo "NOT RUN: the phone is not ready"; exit 1; }; echo "$pre" | grep -E 'temperature|level'
LOCKED=
back() { [ -e $B/PHONE-STOP ] || mv $B/PHONE-STOP.aside $B/PHONE-STOP; [ -z "$LOCKED" ] || $B/phonelock.sh release vkrows2; }; trap back EXIT; trap 'exit 1' INT TERM HUP
mv $B/PHONE-STOP $B/PHONE-STOP.aside && $B/phonelock.sh take vkrows2 10 || exit 1; LOCKED=1
adb shell "mkdir -p $P" && adb push $D/vkrows $P/ >/dev/null && adb shell "chmod 755 $P/vkrows" || { echo "NOT RUN: push failed"; exit 1; }
[ "$(adb shell "cd $P && cat vkrows | sha256sum" | cut -c1-64)" = "$(cd $D && cat vkrows | shasum -a 256 | cut -c1-64)" ] || { echo "NOT RUN: what arrived is not what was sent"; exit 1; }
sh $D/dark.sh || { echo "NOT RUN: the screen is lit"; exit 1; }
adb shell 'dumpsys trust | grep -m1 -oE "deviceLocked=[01]"' | tr -d '\r' | grep -qx deviceLocked=1 || { echo "NOT RUN: the phone is not locked"; exit 1; }
[ "$(adb shell 'ps -A | grep -cE "libikernel|gpuhost"' | tr -d '\r')" = 0 ] || { echo "NOT RUN: iOS is on"; exit 1; }
up=$(adb shell 'cut -d. -f1 /proc/uptime' | tr -d '\r'); [ -n "$up" ] || { echo "NOT RUN: no uptime"; exit 1; }; mkdir -p $O
perl -e 'alarm 90; exec @ARGV' adb shell "cd $P && timeout -s KILL 60 ./vkrows --second; echo exit=\$?" > $O/log.txt 2>&1
grep -aE '^(device|plug|picture.*wrong|RESULT|FAIL|HANG)|exit=' $O/log.txt | cut -c1-260
alive() { sleep 2; up2=$(perl -e 'alarm 20; exec @ARGV' adb shell 'cut -d. -f1 /proc/uptime' | tr -d '\r'); echo "uptime $up -> ${up2:-NO ANSWER}"; [ "${up2:-0}" -ge "$up" ] || { echo "STOP: THE PHONE RESTARTED OR IS GONE"; exit 4; }; }
alive
adb shell "rm -r $P"; python3 $D/read2.py $O/log.txt | tee $O/read.txt; grep -q '^exit=0' $O/log.txt
