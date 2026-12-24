#!/bin/sh
# make.sh: vkrows for this Mac (its look alone, on SwiftShader) and for the phone, into $OUT, or $PVRSP/vkrows. Nothing is sent. Run it through $PVRSP/onebuild.sh.
. /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/env.sh; R=$(cd "$(dirname "$0")" && pwd); D=${OUT:-$PVRSP/vkrows}; N=~/Android/sdk/ndk/29.0.14206865; I=$N/toolchains/llvm/prebuilt/darwin-x86_64
[ ! -e $D/out ] || { echo "it ran already"; exit 1; }
G=$(ls $N/shader-tools/*/glslc | head -1); V=$(ls $N/shader-tools/*/spirv-val | head -1); T=$(mktemp -d); trap 'rm -r "$T"' EXIT; : > $T/shaders.h
for s in row.vert row.frag row3.frag row.comp plug.frag; do
  $G --target-env=vulkan1.3 -O -o $T/$s.spv $R/$s && $V --target-env vulkan1.3 $T/$s.spv && $G --target-env=vulkan1.3 -O -mfmt=c -o $T/$s.c $R/$s || exit 1
  { printf 'static const uint32_t %s[] = ' "$(echo $s | tr . _)"; cat $T/$s.c; echo ';'; } >> $T/shaders.h; done
mkdir -p $T/inc && ln -s $I/sysroot/usr/include/vulkan $I/sysroot/usr/include/vk_video $T/inc/ || exit 1
W="-O2 -Wall -Wextra -Werror -Wno-missing-field-initializers"
cc $W -I$T -I$T/inc -o $D/vkrows_mac $R/vkrows.c || exit 1
$I/bin/aarch64-linux-android33-clang $W -I$T -o $D/vkrows $R/vkrows.c -ldl && $I/bin/llvm-strip $D/vkrows || exit 1
$I/bin/aarch64-linux-android33-clang -O2 -shared -fPIC -o $D/fulllog_gfx.so $R/../fulllog_gfx.c -ldl && $I/bin/llvm-strip $D/fulllog_gfx.so || exit 1
ls -l $D/vkrows $D/vkrows_mac $D/fulllog_gfx.so
