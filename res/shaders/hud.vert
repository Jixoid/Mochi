#version 450

#extension GL_EXT_buffer_reference : require
#extension GL_EXT_buffer_reference_uvec2 : require
#extension GL_EXT_scalar_block_layout : require

struct HudQuad {
	vec4 rect;
	vec4 color;
	uint glyph_lo;
	uint glyph_hi;
	uint kind;
	uint _pad;
};

layout(buffer_reference, scalar) readonly buffer HudQuadBuffer {
	HudQuad quads[];
};

layout(push_constant, scalar) uniform PushConstants {
	uvec2 data_address;
	vec2 screen_size;
} pc;

layout(location = 0) out vec4 out_color;
layout(location = 1) out vec2 out_uv;
layout(location = 2) flat out uvec3 out_glyph;

void main() {
	vec2 corners[6] = vec2[6](
		vec2(0.0, 0.0),
		vec2(1.0, 0.0),
		vec2(1.0, 1.0),
		vec2(0.0, 0.0),
		vec2(1.0, 1.0),
		vec2(0.0, 1.0)
	);

	vec2 uv = corners[gl_VertexIndex];
	HudQuadBuffer qbuf = HudQuadBuffer(pc.data_address);
	HudQuad q = qbuf.quads[gl_InstanceIndex];

	vec2 px = q.rect.xy + uv * q.rect.zw;
	vec2 ndc = (px / max(pc.screen_size, vec2(1.0))) * 2.0 - 1.0;
	ndc.y = -ndc.y;

	out_color = q.color;
	out_uv = uv;
	out_glyph = uvec3(q.glyph_lo, q.glyph_hi, q.kind);
	gl_Position = vec4(ndc, 0.0, 1.0);
}
