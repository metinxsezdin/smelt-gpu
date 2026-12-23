#!/bin/sh
# nocamera.sh on|off|report OUTDIR: one iOS boot in which cameracaptured gets no GPU (VULKAN-FREE-PLAN.md section 8). The user's yes first.
# iDroid's own switch, `--gpu-not cameracaptured` in the app's files/ikernel.args: ikernel then also leaves the camera out of the hardware iOS sees, so iOS has
# no camera until the next boot without it. The same as the app's setting "iPhone camera" off, but without touching the settings. Starts and stops nothing.
#   on      with iOS off: keeps files/ikernel.args in OUTDIR and adds the two lines; then the user (or the run's script) boots iOS
#   report  with iOS on: what to look at; reads only
#   off     with iOS off: puts files/ikernel.args back as it was, and checks it
# OUTDIR: outside any git repository. Needs ANDROID_SERIAL and, for on and off, the phone lock held by the caller.
P="run-as dev.idroid.panel"; F=files/ikernel.args; W=$1; O=$2
die() { echo "nocamera: $1"; exit 1; }
sh_() { adb -s "$ANDROID_SERIAL" shell "$@" </dev/null | tr -d '\r'; }
[ -n "$ANDROID_SERIAL" ] && [ -n "$O" ] && [ $# = 2 ] || die "usage: nocamera.sh on|off|report OUTDIR, with ANDROID_SERIAL"
mkdir -p "$O" && O=$(cd "$O" && pwd) || die "cannot make $O"
git -C "$O" rev-parse --git-dir >/dev/null 2>&1 && die "$O is inside a git repository"
ios=$(sh_ 'ps -A -o NAME | grep -cE "^libikernel|libgpuhost"'); case $ios in ''|*[!0-9]*) die "no answer from the phone";; esac
now() { sh_ "$P sh -c '[ -e $F ] && cat $F; :'"; }
is() { sh_ "$P sh -c '[ -e $F ] && echo present || echo absent'"; }

case $W in
on)
  [ "$ios" = 0 ] || die "iOS is on: it reads the file only when it starts"
  [ ! -e "$O/state" ] || die "$O already holds a kept file: run off first, or choose another folder"
  s=$(is); case $s in present|absent) ;; *) die "cannot read the app's files ('$s')";; esac
  now > "$O/ikernel.args.before"
  grep -q 'gpu-not\|gpu-only' "$O/ikernel.args.before" && die "the file already names programs for the GPU: look at $O/ikernel.args.before"
  echo "$s" > "$O/state"
  { cat "$O/ikernel.args.before"; printf '%s\n' --gpu-not cameracaptured; } > "$O/ikernel.args.run"
  adb -s "$ANDROID_SERIAL" shell "$P sh -c 'cat > $F'" < "$O/ikernel.args.run"
  now | cmp -s - "$O/ikernel.args.run" || die "the file on the phone is not what was written: run off"
  echo "on: the next iOS boot has no camera and gives cameracaptured no GPU ($s before)";;
off)
  [ "$ios" = 0 ] || die "iOS is on: shut it down in the app first"
  [ -e "$O/state" ] || die "nothing kept in $O"
  if [ "$(cat "$O/state")" = absent ]; then sh_ "$P rm $F"; [ "$(is)" = absent ] || die "the file is still there"
  else
    adb -s "$ANDROID_SERIAL" shell "$P sh -c 'cat > $F'" < "$O/ikernel.args.before"
    now | cmp -s - "$O/ikernel.args.before" || die "the file is not as before: $O/ikernel.args.before"
  fi
  mv "$O/state" "$O/state.done"; echo "off: ikernel.args is as it was; the next boot has the camera again";;
report)
  [ "$ios" != 0 ] || die "iOS is off"
  L=files/gpu-host.log
  echo "cameracaptured with a GPU:   $(sh_ "$P grep -acE 'client [0-9]+ opened \([0-9]+ cameracaptured' $L")   (must be 0; 1 in all 52 runs of 2026-12-23)"
  one() { sh_ 'ps -A -o PID,NAME,TIME | grep cameracaptured' | tr -s ' ' | tr '\n' ';'; }
  a=$(one); sleep "${WAIT:-30}"; b=$(one)
  echo "cameracaptured now:           ${a:-none}"
  echo "the same ${WAIT:-30} s later:          ${b:-none}   (another number each time: it aborts again and again, STOP; a rising time: it is busy)"
  echo "programs with a GPU: $(sh_ "$P grep -aoE 'client [0-9]+ opened \([0-9]+ [A-Za-z_]+' $L" | sed 's/.* //' | sort | uniq -c | tr -s ' ' | tr '\n' ';')"
  echo "crash log lines: $(sh_ 'logcat -d -b crash 2>/dev/null | wc -l')";;
*) die "on, off or report";;
esac
