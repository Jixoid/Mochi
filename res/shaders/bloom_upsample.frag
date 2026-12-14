#version 450
#extension GL_EXT_nonuniform_qualifier : enable

layout(location = 0) in vec2 in_uv;
layout(location = 0) out vec4 out_color;

layout(set = 0, binding = 0) uniform texture2D u_textures[];
layout(set = 0, binding = 2) uniform sampler u_samplers[];

layout(push_constant) uniform BloomUpsamplePushConstants {
	vec2 src_texel_size;
	float filter_radius;
	uint src_tex_id;
} pc;

void main() {
	// 9-tap 3x3 tent filter (Jorge Jimenez 2014)
	vec2 d = pc.src_texel_size * max(pc.filter_radius, 0.25);

	vec3 a = texture(sampler2D(u_textures[nonuniformEXT(pc.src_tex_id)], u_samplers[0]), in_uv + vec2(-d.x,  d.y)).rgb;
	vec3 b = texture(sampler2D(u_textures[nonuniformEXT(pc.src_tex_id)], u_samplers[0]), in_uv + vec2( 0.0,  d.y)).rgb;
	vec3 c = texture(sampler2D(u_textures[nonuniformEXT(pc.src_tex_id)], u_samplers[0]), in_uv + vec2( d.x,  d.y)).rgb;

	vec3 e = texture(sampler2D(u_textures[nonuniformEXT(pc.src_tex_id)], u_samplers[0]), in_uv + vec2(-d.x,  0.0)).rgb;
	vec3 f = texture(sampler2D(u_textures[nonuniformEXT(pc.src_tex_id)], u_samplers[0]), in_uv).rgb;
	vec3 g = texture(sampler2D(u_textures[nonuniformEXT(pc.src_tex_id)], u_samplers[0]), in_uv + vec2( d.x,  0.0)).rgb;

	vec3 h = texture(sampler2D(u_textures[nonuniformEXT(pc.src_tex_id)], u_samplers[0]), in_uv + vec2(-d.x, -d.y)).rgb;
	vec3 i = texture(sampler2D(u_textures[nonuniformEXT(pc.src_tex_id)], u_samplers[0]), in_uv + vec2( 0.0, -d.y)).rgb;
	vec3 j = texture(sampler2D(u_textures[nonuniformEXT(pc.src_tex_id)], u_samplers[0]), in_uv + vec2( d.x, -d.y)).rgb;

	vec3 result = f * 4.0;
	result += (b + e + g + i) * 2.0;
	result += (a + c + h + j);
	result *= (1.0 / 16.0);

	out_color = vec4(max(result, vec3(0.0)), 1.0);
}
