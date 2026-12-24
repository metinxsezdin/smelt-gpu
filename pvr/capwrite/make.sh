#!/bin/sh
# make.sh: the package $PVRSP/capwrite: the program, the loggers, the shaders, jobs.txt; then every job on this Mac (SwiftShader, KosmicKrisp), without a phone. Not after the run.
. /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/env.sh; R=$(cd "$(dirname "$0")" && pwd); D=$PVRSP/capwrite; N=~/Android/sdk/ndk/29.0.14206865; I=$N/toolchains/llvm/prebuilt/darwin-x86_64; E=~/Android/sdk/emulator/lib64/vulkan
[ ! -e $D/out ] && [ ! -e $D/runs.txt ] || { echo "it ran already"; exit 1; }
G=$(ls $N/shader-tools/*/glslc | head -1); V=$(ls $N/shader-tools/*/spirv-val | head -1); mkdir -p $D/push/tex/pat $D/push/tex/down $D/logs
c() { $G --target-env=vulkan1.3 -O -I $R -o $2 $R/$1 && $V --target-env vulkan1.3 $2; }
for f in pat down; do c quad.vert $D/push/tex/$f/tri.vert.spv && c $f.frag $D/push/tex/$f/tri.frag.spv && c $f.comp $D/push/tex/$f/tri.comp.spv || exit 1; done; c pat.frag $D/push/tex/down/pat.frag.spv || exit 1
W="-O2 -Wall -Wextra -Werror -Wno-missing-field-initializers"; $I/bin/aarch64-linux-android33-clang $W -s -o $D/push/captri $R/capwrite.c -lvulkan -lm || exit 1
for l in vadump_gfx fulllog_gfx; do $I/bin/aarch64-linux-android33-clang -O2 -s -shared -fPIC -o $D/push/$l.so $R/../$l.c -ldl || exit 1; done
T=$(mktemp -d); trap 'rm -r "$T"' EXIT; mkdir $T/inc; ln -s $I/sysroot/usr/include/vulkan $I/sysroot/usr/include/vk_video $T/inc/; cc $W -I$T/inc -o $T/mac $R/capwrite.c -L$E -lvulkan -Wl,-rpath,$T || exit 1; ln -s $E/libvulkan.dylib $T/libvulkan.1.dylib
{ echo "# capwrite (pvr/capwrite/make.sh)"; echo "q plain q=1 dir=tex/pat"
for a in 0 1; do t=$([ $a = 1 ] && echo a); for s in 64x28 16x7 100x36 34x36; do w=${s%x*}; h=${s#*x}; echo "r$t""_$s va w=$w h=$h rows=1 alias=$a dir=tex/pat"; echo "o$t""_$s va w=$w h=$h alias=$a dir=tex/pat"; done
for k in 1 2; do echo "h$t""_$k va w=128 h=128 pat=$k alias=$a dir=tex/pat"; echo "hr$t""_$k va w=128 h=128 pat=$k rows=1 alias=$a dir=tex/pat"; done
for k in 1 2 3; do echo "l$t""_$k va w=128 h=56 lv=4 to=$k alias=$a dir=tex/down"; done
for k in 2 3 4 5 6; do echo "c$t""_$k va w=512 h=224 lv=7 to=1 n=$k alias=$a dir=tex/down"; done
echo "s$t""_68x72 va w=68 h=72 lv=4 to=1 n=3 alias=$a dir=tex/down"
echo "r$t""_64x28_log log w=64 h=28 rows=1 alias=$a dir=tex/pat"; echo "c$t""_3_log log w=512 h=224 lv=7 to=1 n=3 alias=$a dir=tex/down"; echo "c$t""_6_log log w=512 h=224 lv=7 to=1 n=6 alias=$a dir=tex/down"; done; } > $D/jobs.txt
grep -vc '^#' $D/jobs.txt
for v in vk_swiftshader_icd libkosmickrisp_icd; do ( cd $D/push; export VK_ICD_FILENAMES=$E/$v.json VK_DRIVER_FILES=$E/$v.json; grep -v '^#\|_log ' ../jobs.txt | while read n m args; do echo "== $n: $($T/mac $args 2>&1 | grep -E 'RESULT|MODEL|FAIL|DEVICE' | tr '\n' '|')"; done ) > $D/logs/$v.txt 2>&1; echo "$v: $(grep -c 'RESULT PASS' $D/logs/$v.txt) pass, $(grep -c 'RESULT SKIP' $D/logs/$v.txt) skip, $(grep -c 'DIFFERENT' $D/logs/$v.txt) different, $(grep -c FAIL $D/logs/$v.txt) fail, $(grep -vc RESULT $D/logs/$v.txt) without a result"; done
