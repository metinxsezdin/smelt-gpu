#version 450
// Nine taps of a picture of the same size, their mean, and one step of 8 bits more: a picture of one colour comes out one step brighter, exactly.
layout(set = 0, binding = 0) uniform sampler2D src;
layout(push_constant) uniform P { vec2 size; } p;
layout(location = 0) out vec4 o;
void main() {
  vec2 at = gl_FragCoord.xy / p.size; vec4 s = vec4(0);
  for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) s += textureLod(src, at + vec2(x, y) * 1.5 / p.size, 0.0);
  o = s / 9.0 + vec4(1, 1, 1, 0) / 255.0;
}
