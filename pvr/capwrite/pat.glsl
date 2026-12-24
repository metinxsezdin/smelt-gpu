// What a pixel holds, by its place and the kind asked for (capwrite.c, pat=): the same source for the pass and the kernel.
vec4 pattern(ivec2 at, ivec2 size, int kind) {
  int i = at.x + at.y * size.x;
  if (kind == 0) return vec4(float((at.x * 3 + 1) & 255), float((at.y * 5 + 2) & 255), float((at.x ^ at.y) & 255), 255.0) / 255.0;
  float v = kind == 1 ? unpackHalf2x16(uint(i & 0x3fff)).x : uintBitsToFloat(floatBitsToUint((float(i / 64) + 0.5) / 255.0) + uint(i % 64) - 32u);
  return vec4(1.0 - v, v * 0.5, v, 1.0);
}
