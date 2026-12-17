#version 450
// captri: one flat colour from push constants (offset 32, after the vertex stage's range).
layout(push_constant) uniform P { layout(offset = 32) vec4 c; } p;
layout(location = 0) out vec4 o;
void main() { o = p.c; }
