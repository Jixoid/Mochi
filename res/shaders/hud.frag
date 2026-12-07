#version 450

layout(location = 0) in vec4 in_color;
layout(location = 1) in vec2 in_uv;
layout(location = 2) flat in uvec3 in_glyph;

layout(location = 0) out vec4 out_color;

void main() {
	if (in_glyph.z == 1u) {
		uint col = min(uint(in_uv.x * 8.0), 7u);
		uint row = min(uint(in_uv.y * 8.0), 7u);
		uint word = (row < 4u) ? in_glyph.x : in_glyph.y;
		uint shift = (row & 3u) * 8u + col;
		if (((word >> shift) & 1u) == 0u) {
			discard;
		}
	}
	out_color = in_color;
}
