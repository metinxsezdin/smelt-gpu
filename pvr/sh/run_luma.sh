#!/bin/sh
# run_luma.sh OUTDIR JOBDIR [--dry]: smelt-cmd's `luma run` once on the phone, without iOS and Vulkan. Our own GPU submits: one compute kick, never a retry.
#   OUTDIR   outside any git repository, and without a log.txt yet
#   JOBDIR   made by `luma prepare` (job.va, job.txt). It holds vendor code: never in git
#   --dry    print the phone commands; no adb, no lock
# LUMA: the phone's program (default $PVRSP/hybrid/vkfree/run/luma). Needs ANDROID_SERIAL, iOS off and no PHONE-STOP file (this script never moves that
# file). Takes the phone lock itself. Exit: 0 every word right, 2 and 3 refused or a kernel error, 5 a wrong word, 1 not run, 4 STOP: a hang, a reboot or a
# lost phone. After 4 do not run it again; tell the user. (After run_replay.sh.)
D=/data/local/tmp/smeltluma; N=luma; LIMIT=20
P=${PVRSP:-/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17}
LOCK=/Users/ecemnurerdem/idroid-build/phonelock.sh
BIN=${LUMA:-$P/hybrid/vkfree/run/luma}
die() { echo "run_luma: $1"; exit "${2:-1}"; }
OUT=$1; JOB=$2; DRY=$3
[ -n "$JOB" ] && [ $# -le 3 ] && { [ -z "$DRY" ] || [ "$DRY" = --dry ]; } || die "usage: run_luma.sh OUTDIR JOBDIR [--dry]"
mkdir -p "$OUT" && OUT=$(cd "$OUT" && pwd) || die "cannot make $OUT"
git -C "$OUT" rev-parse --git-dir >/dev/null 2>&1 && die "$OUT is inside a git repository: phone output stays out of git"
[ -e "$OUT/log.txt" ] && die "$OUT/log.txt exists: choose another folder"
[ -f "$JOB/job.va" ] && [ -f "$JOB/job.txt" ] || die "no job in $JOB"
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
phone 60 shell "rm -rf $D; mkdir -p $D/job" && phone 120 push "$BIN" $D/luma >&2 && phone 120 push "$JOB/job.va" "$JOB/job.txt" $D/job/ >&2 &&
  phone 20 shell "chmod 755 $D/luma" || die "push failed"
i=$(ios); [ "$i" = 0 ] || die "iOS came up ('$i')"
r=$(phone $((LIMIT + 30)) shell "cd $D && timeout -s KILL $LIMIT ./luma run job > log.txt 2>&1; echo exit=\$?" | tr -d '\r')
echo "luma: ${r:-no answer}"
phone 60 pull $D/log.txt "$OUT/log.txt" >&2 || echo "pull of the log failed"
u1=$(up)
[ -n "$DRY" ] && exit 0
number "$u1" || die "STOP: the phone does not answer after the run" 4
[ "$u1" -ge "$u0" ] || die "STOP: the phone rebooted (uptime $u0 -> $u1)" 4
echo "uptime $u0 -> $u1"
cat "$OUT/log.txt"
case $r in exit=[0235]) exit "${r#exit=}";; *) die "STOP: $r" 4;; esac
