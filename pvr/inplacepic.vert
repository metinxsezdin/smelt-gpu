#version 450
// inplacepic: a quad over the whole target from four corners, 0 to 3: x is bit 0, y is bit 1, from the top; uv is exactly the draw's corner value at each corner
layout(push_constant) uniform P { vec2 a; vec2 b; } p;
layout(location = 0) noperspective out vec2 uv;
layout(location = 1) noperspective out vec4 col;
void main() {
  bool x = (gl_VertexIndex & 1) != 0, y = (gl_VertexIndex & 2) != 0;
  gl_Position = vec4(x ? 1.0 : -1.0, y ? 1.0 : -1.0, 0.5, 1.0);
  uv = vec2(x ? p.b.x : p.a.x, y ? p.b.y : p.a.y);
  col = vec4(0.0);
}
