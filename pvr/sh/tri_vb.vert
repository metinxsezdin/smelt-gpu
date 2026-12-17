#version 450
// captri vb=1: positions (already banded by captri.c) from a vertex buffer, one vec2 per vertex.
layout(location = 0) in vec2 pos;
void main() { gl_Position = vec4(pos, 0.5, 1.0); }
