#!/bin/sh
# run_replay.sh OUTDIR JOBDIR [--compare | --draws A..B | --chain DISPLAYDIR] [--dry]: platform's `ui_replay` once on the phone, without iOS and Vulkan.
# Our own GPU submits: one, with --chain two; never a retry. What it does and says: platform/examples/ui_replay.rs.
#   OUTDIR      outside any git repository, and without a log.txt yet: log.txt, picture.bgra, display.rgba
#   JOBDIR      a dump of SMELT_UI_DUMP: tri.cmd, tri_va.bin; for all but the plain replay also before.bgra and vulkan.bgra
#   --dry       print the phone commands; no adb, no lock
# UI_REPLAY: the phone's program (default $PVRSP/hybrid/vkfree/run/ui_replay). PM4: pm4's files (default $PVRSP/ios3pm/pm4).
# Needs ANDROID_SERIAL, iOS off and no PHONE-STOP file (this script never moves that file). Takes the phone lock itself.
# Exit: the program's own (0 good, 2 and 3 refused or a kernel error, 5 a picture is wrong or shows nothing), 1 not run, 4 STOP: a hang, a reboot or a
# lost phone. After 4 do not run it again; tell the user.
D=/data/local/tmp/smeltreplay; N=replay; LIMIT=20
P=${PVRSP:-/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17}
LOCK=/Users/ecemnurerdem/idroid-build/phonelock.sh
BIN=${UI_REPLAY:-$P/hybrid/vkfree/run/ui_replay}; PM4=${PM4:-$P/ios3pm/pm4}
die() { echo "run_replay: $1"; exit "${2:-1}"; }

OUT=; JOB=; DRY=; MODE=; SHOW=
while [ $# -gt 0 ]; do case $1 in
  --dry) DRY=1;;
  --compare) MODE=--compare;;
  --draws) case $2 in *[!0-9.]*|'') die "--draws A..B";; esac; MODE="--draws $2"; shift;;
  --chain) SHOW=$2; [ -n "$SHOW" ] || die "--chain DISPLAYDIR"; MODE="--chain show display.rgba"; shift;;
  -*) die "unknown option $1";;
  *) if [ -z "$OUT" ]; then OUT=$1; elif [ -z "$JOB" ]; then JOB=$1; else die "one job a run"; fi;;
esac; shift; done
[ -n "$JOB" ] || die "usage: run_replay.sh OUTDIR JOBDIR [--compare | --draws A..B | --chain DISPLAYDIR] [--dry]"
mkdir -p "$OUT" && OUT=$(cd "$OUT" && pwd) || die "cannot make $OUT"
git -C "$OUT" rev-parse --git-dir >/dev/null 2>&1 && die "$OUT is inside a git repository: phone output stays out of git"
[ -e "$OUT/log.txt" ] && die "$OUT/log.txt exists: choose another folder"
F=; for f in tri.cmd tri_va.bin; do [ -f "$JOB/$f" ] && [ -f "$PM4/$f" ] || die "no $f"; F="$F $JOB/$f"; done
[ -n "$MODE" ] && for f in before.bgra vulkan.bgra; do [ -f "$JOB/$f" ] && F="$F $JOB/$f"; done
[ -z "$SHOW" ] || { [ -f "$SHOW/tri.cmd" ] && [ -f "$SHOW/tri_va.bin" ]; } || die "no job in $SHOW"
[ -x "$BIN" ] || die "no program $BIN"

if [ -n "$DRY" ]; then
  phone() { shift; echo "DRY adb $*" >&2; case "$*" in *'grep -c'*) echo 0;; *uptime*) echo 1;; *exit=*) echo exit=0;; esac; }
  lock() { echo "DRY phonelock.sh $*"; }
else
  [ -n "$ANDROID_SERIAL" ] || die "ANDROID_SERIAL is not set"
  # phone SECONDS adb-args...: the alarm ends our own adb client only (macOS has no timeout).
  phone() { s=$1; shift; perl -e 'alarm shift; exec @ARGV' "$s" adb -s "$ANDROID_SERIAL" "$@"; }
  lock() { "$LOCK" "$@"; }
fi
# Both print nothing when the phone does not answer.
ios() { phone 20 shell 'ps -A -o NAME | grep -cE "^libikernel|libgpuhost"' | tr -d '\r'; }
up() { phone 20 shell 'cut -d. -f1 /proc/uptime' | tr -d '\r'; }
number() { case $1 in ''|*[!0-9]*) return 1;; esac; }

lock take $N 1 || die "no lock (PHONE-STOP or another user)"
PUSHED=
finish() {
  trap - EXIT INT TERM
  [ -n "$PUSHED" ] && phone 20 shell "rm -rf $D; ls -d $D 2>&1" | tr -d '\r'
  lock release $N
}
trap finish EXIT; trap 'exit 1' INT TERM

i=$(ios); [ "$i" = 0 ] || die "iOS is on, or no answer from the phone ('$i')"
u0=$(up); number "$u0" || die "cannot read the uptime"
PUSHED=1
phone 60 shell "rm -rf $D; mkdir -p $D/pm4 $D/job $D/show" && phone 120 push "$BIN" $D/ui_replay >&2 && phone 120 push "$PM4/tri.cmd" "$PM4/tri_va.bin" $D/pm4/ >&2 &&
  phone 120 push $F $D/job/ >&2 && { [ -z "$SHOW" ] || phone 120 push "$SHOW/tri.cmd" "$SHOW/tri_va.bin" $D/show/ >&2; } && phone 20 shell "chmod 755 $D/ui_replay" || die "push failed"
i=$(ios); [ "$i" = 0 ] || die "iOS came up ('$i')"
r=$(phone $((LIMIT + 30)) shell "cd $D && timeout -s KILL $LIMIT ./ui_replay $MODE pm4 job picture.bgra > log.txt 2>&1; echo exit=\$?" | tr -d '\r')
echo "ui_replay: ${r:-no answer}"
phone 60 pull $D/log.txt "$OUT/log.txt" >&2 || echo "pull of the log failed"
phone 120 pull $D/picture.bgra "$OUT/picture.bgra" >&2 || echo "no picture"
[ -z "$SHOW" ] || phone 120 pull $D/display.rgba "$OUT/display.rgba" >&2 || echo "no display picture"
u1=$(up)
[ -n "$DRY" ] && exit 0
number "$u1" || die "STOP: the phone does not answer after the run" 4
[ "$u1" -ge "$u0" ] || die "STOP: the phone rebooted (uptime $u0 -> $u1)" 4
echo "uptime $u0 -> $u1"
grep -aE '^(submit|RESULT|COMPARE|DISPLAY|DRAWS|draws|against|chain|vulkan|the first|picture|display|ui_replay)|replay-kick: (ok|hang)' "$OUT/log.txt"
case $r in exit=[0235]) exit "${r#exit=}";; *) die "STOP: $r" 4;; esac
