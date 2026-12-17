#!/bin/sh
# Checks captri's option rules for every job of a batch on the Mac, before the batch goes on the list.
# usage: optcheck.sh BATCHDIR [CAPTRI_MAC]   (CAPTRI_MAC: captri19.c built for the Mac with -Wl,-undefined,dynamic_lookup
# and the NDK vulkan headers; CAPTRI_PARSE_ONLY stops it before the first Vulkan call). Exit 1 if any job is refused.
B=$1; C=${2:-captri19_mac}; bad=0
while read -r name mode args; do
  [ -z "$name" ] && continue
  a=$(echo "$args" | sed 's/ dir=[^ ]*//')
  r=$(CAPTRI_PARSE_ONLY=1 "$C" $a 2>&1 | tail -1)
  if [ "$r" = "PARSE OK" ]; then echo "ok      $name"; else echo "REFUSED $name: $r"; bad=1; fi
done < "$B/jobs.txt"
exit $bad
