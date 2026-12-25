#version 450
// Keeps the GPU's pixel side busy: loops as asked for, over the whole target.
layout(push_constant) uniform P { int loops; } p;
layout(location = 0) out vec4 o;
void main() { vec4 v = gl_FragCoord * 0.001; for (int i = 0; i < p.loops; i++) v = fract(v * 1.37 + v.yzwx * 0.61 + 0.113); o = v; }
