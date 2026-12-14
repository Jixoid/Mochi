#version 450
#extension GL_EXT_nonuniform_qualifier : enable

layout(location = 0) in vec2 in_uv;
layout(location = 0) out vec4 out_color;

layout(set = 0, binding = 0) uniform texture2D u_textures[];
layout(set = 0, binding = 2) uniform sampler u_samplers[];

layout(push_constant) uniform BloomDownsamplePushConstants {
	vec2 src_texel_size;
	float threshold;
	float soft_knee;
	uint src_tex_id;
	uint mip_level;
	uint _pad0;
	uint _pad1;
} pc;

float luminance(vec3 c) {
	return dot(c, vec3(0.2126, 0.7152, 0.0722));
}

float karis_weight(vec3 c) {
	return 1.0 / (1.0 + luminance(c));
}

vec3 prefilter(vec3 color) {
	float brightness = max(max(color.r, color.g), color.b);
	float knee = max(pc.threshold * pc.soft_knee, 1e-5);
	float soft = brightness - pc.threshold + knee;
	soft = clamp(soft, 0.0, 2.0 * knee);
	soft = soft * soft / (4.0 * knee + 1e-5);
	float contribution = max(soft, brightness - pc.threshold) / max(brightness, 1e-5);
	return max(color * contribution, vec3(0.0));
}

vec3 sample_src(vec2 offset) {
	vec3 c = max(texture(sampler2D(u_textures[nonuniformEXT(pc.src_tex_id)], u_samplers[0]), in_uv + offset * pc.src_texel_size).rgb, vec3(0.0));
	// Guard against NaN/Inf from extreme HDR values
	c = min(c, vec3(65504.0));
	if (pc.mip_level == 0u) {
		c = prefilter(c);
	}
	return c;
}

void main() {
	// Call of Duty: Advanced Warfare (Jorge Jimenez 2014) 13-tap box downsample
	vec3 a = sample_src(vec2(-2.0,  2.0));
	vec3 b = sample_src(vec2( 0.0,  2.0));
	vec3 c = sample_src(vec2( 2.0,  2.0));

	vec3 d = sample_src(vec2(-2.0,  0.0));
	vec3 e = sample_src(vec2( 0.0,  0.0));
	vec3 f = sample_src(vec2( 2.0,  0.0));

	vec3 g = sample_src(vec2(-2.0, -2.0));
	vec3 h = sample_src(vec2( 0.0, -2.0));
	vec3 i = sample_src(vec2( 2.0, -2.0));

	vec3 j = sample_src(vec2(-1.0,  1.0));
	vec3 k = sample_src(vec2( 1.0,  1.0));
	vec3 l = sample_src(vec2(-1.0, -1.0));
	vec3 m = sample_src(vec2( 1.0, -1.0));

	vec3 result;
	if (pc.mip_level == 0u) {
		// Karis average on mip 0 suppresses subpixel specular fireflies
		vec3 g0 = (a + b + d + e) * 0.25;
		vec3 g1 = (b + c + e + f) * 0.25;
		vec3 g2 = (d + e + g + h) * 0.25;
		vec3 g3 = (e + f + h + i) * 0.25;
		vec3 g4 = (j + k + l + m) * 0.25;

		float w0 = karis_weight(g0) * 0.125;
		float w1 = karis_weight(g1) * 0.125;
		float w2 = karis_weight(g2) * 0.125;
		float w3 = karis_weight(g3) * 0.125;
		float w4 = karis_weight(g4) * 0.5;

		float w_sum = max(w0 + w1 + w2 + w3 + w4, 1e-5);
		result = (g0 * w0 + g1 * w1 + g2 * w2 + g3 * w3 + g4 * w4) / w_sum;
	} else {
		result = e * 0.125;
		result += (a + c + g + i) * 0.03125;
		result += (b + d + f + h) * 0.0625;
		result += (j + k + l + m) * 0.125;
	}

	out_color = vec4(max(result, vec3(0.0)), 1.0);
}
