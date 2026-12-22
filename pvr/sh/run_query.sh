#!/bin/sh
# run_query.sh OUTDIR [--dry] [CASE...]: builds pvr/memq.c, runs it once on the phone, saves OUTDIR/memq.txt, cleans up.
# memq asks the vendor's Vulkan questions and makes a few allocations; it submits nothing to the GPU (EXTERNAL-MEMORY.md).
#   OUTDIR   outside any git repository, and without a memq.txt yet
#   --dry    build and print the phone commands; no adb, no lock
#   CASE...  only these cases (their names: the CASE lines of a finished memq.txt)
# Needs ANDROID_SERIAL, iOS off and no PHONE-STOP file (this script never moves that file). Takes the phone lock itself.
# Exit: 0 the whole list ran, 1 not run or incomplete, 3 STOP: a hang, a reboot or a lost phone. After 3 do not run it again; tell the user.
D=/data/local/tmp/smeltmemq; N=memq; LIMIT=120
LOCK=/Users/ecemnurerdem/idroid-build/phonelock.sh
HERE=$(cd "$(dirname "$0")/.." && pwd) || exit 1
NDK=${NDK:-$HOME/Android/sdk/ndk/29.0.14206865}
die() { echo "run_query: $1"; exit "${2:-1}"; }

OUT=; DRY=; CASES=
for a; do case $a in
  --dry) DRY=1;;
  -*) die "unknown option $a";;
  *[!A-Za-z0-9_./-]*) die "bad argument $a";;
  *) if [ -z "$OUT" ]; then OUT=$a; else CASES="$CASES $a"; fi;;
esac; done
[ -n "$OUT" ] || die "usage: run_query.sh OUTDIR [--dry] [CASE...]"
mkdir -p "$OUT" && OUT=$(cd "$OUT" && pwd) || die "cannot make $OUT"
git -C "$OUT" rev-parse --git-dir >/dev/null 2>&1 && die "$OUT is inside a git repository: phone output stays out of git"
[ -e "$OUT/memq.txt" ] && die "$OUT/memq.txt exists: choose another folder"

"$NDK"/toolchains/llvm/prebuilt/darwin-x86_64/bin/aarch64-linux-android33-clang -O2 -Wall -Wextra -Werror \
  -o "$OUT/memq" "$HERE/memq.c" -lvulkan -lnativewindow || die "build failed"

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
phone 60 shell "rm -rf $D; mkdir -p $D" && phone 120 push "$OUT/memq" $D/memq >&2 && phone 20 shell "chmod 755 $D/memq" || die "push failed"
r=$(phone $((LIMIT + 30)) shell "cd $D && timeout -s KILL $LIMIT ./memq$CASES > out.txt 2>&1; echo exit=\$?" | tr -d '\r')
echo "memq: ${r:-no answer}"
phone 60 pull $D/out.txt "$OUT/memq.txt" >&2 || echo "pull failed"
u1=$(up)
[ -n "$DRY" ] && exit 0
number "$u1" || die "STOP: the phone does not answer after the run" 3
[ "$u1" -ge "$u0" ] || die "STOP: the phone rebooted (uptime $u0 -> $u1)" 3
[ "$r" = exit=0 ] || {
  grep -a '^STOP\|end=hung' "$OUT/memq.txt"
  case $r in exit=2) die "wrong case name";; *) die "STOP: memq did not finish ($r)" 3;; esac
}

grep -qax END "$OUT/memq.txt" 2>/dev/null || die "memq ran, but its output did not arrive whole: choose another folder and run again"

echo "== cases that did not end well (none is good)"; grep -a '^CASE' "$OUT/memq.txt" | grep -v 'end=exit:0'
echo "== A. can iDroid's runtime hold a render target it samples in shared linear memory"; grep -a '^RUNTIME way=[sm].*use=plain ' "$OUT/memq.txt"
echo "== B. exported images and buffers"; grep -aE '^(ALLOC .*(step=memory|result=)|FD|REIMPORT .*step=bind)' "$OUT/memq.txt" | cut -c1-200
echo "== C. AHardwareBuffer"; grep -aE '^(AHBVK|AHBIMG .*use=(plain|buffer) )' "$OUT/memq.txt" | cut -c1-260
echo "== all of it: $OUT/memq.txt (what each answer means: EXTERNAL-MEMORY.md)"
