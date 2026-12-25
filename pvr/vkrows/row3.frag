#version 450
// row.frag with iOS's three colours: the first is stored, the other two live in the tile alone.
layout(set = 0, binding = 0) uniform sampler2D src;
layout(push_constant) uniform P { vec2 size; } p;
layout(location = 0) out vec4 o;
layout(location = 1) out vec4 b;
layout(location = 2) out float c;
void main() {
  vec2 at = gl_FragCoord.xy / p.size; vec4 s = vec4(0);
  for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) s += textureLod(src, at + vec2(x, y) * 1.5 / p.size, 0.0);
  o = s / 9.0 + vec4(1, 1, 1, 0) / 255.0; b = s; c = s.x;
}
