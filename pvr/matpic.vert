#version 450
// matpic: one triangle over the whole target; uv runs 0 to 1 over it, so that each pixel has its own texel's middle
layout(location = 0) noperspective out vec2 uv;
layout(location = 1) noperspective out vec4 col;
void main() {
  vec2 c = vec2(gl_VertexIndex == 1 ? 3.0 : -1.0, gl_VertexIndex == 2 ? 3.0 : -1.0);
  gl_Position = vec4(c, 0.5, 1.0);
  uv = c * 0.5 + 0.5;
  col = vec4(0.0);
}
