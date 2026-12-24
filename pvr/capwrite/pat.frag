#version 450
#extension GL_GOOGLE_include_directive : require
layout(push_constant) uniform P { ivec2 size; int kind; int alias; } p;
layout(location = 0) out vec4 o;

#include "pat.glsl"
void main() { ivec2 at = ivec2(gl_FragCoord.xy); o = pattern(at, p.size, p.kind); }
