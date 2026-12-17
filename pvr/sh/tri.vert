#version 450
// captri: positions from gl_VertexIndex only (no vertex buffer). Triangle t = gl_VertexIndex / 3 uses corner
// gl_VertexIndex % 3 of the base triangle v[], squeezed into horizontal band t of n (same formula as captri.c).
layout(push_constant) uniform P { vec2 v[3]; int n; } p;
void main() {
  int t = gl_VertexIndex / 3; vec2 c = p.v[gl_VertexIndex % 3];
  float y = ((c.y + 1.0) * 0.5 + float(t)) / float(p.n) * 2.0 - 1.0;
  gl_Position = vec4(c.x, y, 0.5, 1.0);
}
