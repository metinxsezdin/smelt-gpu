#version 450
// inplacepic: the picture between the copy and the shapes, a texel for each pixel
layout(set = 0, binding = 0) uniform sampler2D t;
layout(location = 0) noperspective in vec2 uv;
layout(location = 0) out vec4 o;
void main() { o = texture(t, uv); }
