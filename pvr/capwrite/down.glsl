// A level from the one before it: thirteen reads with the nearest texel, as many as iOS's own step has, with weights of our own.
vec4 down(ivec2 at, ivec2 size) {
  vec2 c = (vec2(at) + 0.5) / vec2(size), t = 0.5 / vec2(size); vec4 s = textureLod(src, c, 0.0) * 0.19;
  s += (textureLod(src, c + vec2(-t.x, -t.y), 0.0) + textureLod(src, c + vec2(t.x, -t.y), 0.0) + textureLod(src, c + vec2(-t.x, t.y), 0.0) + textureLod(src, c + vec2(t.x, t.y), 0.0)) * 0.11;
  s += (textureLod(src, c + vec2(-2.0 * t.x, 0), 0.0) + textureLod(src, c + vec2(2.0 * t.x, 0), 0.0) + textureLod(src, c + vec2(0, -2.0 * t.y), 0.0) + textureLod(src, c + vec2(0, 2.0 * t.y), 0.0)) * 0.0625;
  return s + (textureLod(src, c + 2.0 * vec2(-t.x, -t.y), 0.0) + textureLod(src, c + 2.0 * vec2(t.x, -t.y), 0.0) + textureLod(src, c + 2.0 * vec2(-t.x, t.y), 0.0) + textureLod(src, c + 2.0 * vec2(t.x, t.y), 0.0)) * 0.03;
}
