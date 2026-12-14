#version 450
#extension GL_EXT_nonuniform_qualifier : enable
#extension GL_EXT_buffer_reference : require
#extension GL_EXT_buffer_reference_uvec2 : require
#extension GL_EXT_scalar_block_layout : require

#include "auto_exposure.glsl"

layout(location = 0) in vec2 in_uv;
layout(location = 0) out vec4 out_color;

layout(set = 0, binding = 0) uniform texture2D u_textures[];
layout(set = 0, binding = 2) uniform sampler u_samplers[];

layout(push_constant) uniform TonemapPushConstants {
	uint hdr_tex_id;
	uint bloom_tex_id;
	uint tonemapper;        // 0=ACES, 1=AgX, 2=Reinhard, 3=Neutral, 4=None
	uint bloom_enabled;
	float exposure;
	float bloom_intensity;
	float contrast;
	float saturation;
	float temperature;
	float tint;
	float vignette_intensity;
	float vignette_smoothness;
	uvec2 exposure_state_address; // auto-exposure state (valid when auto_exposure != 0)
	uint auto_exposure;
	uint _pad0;
} pc;

// ACES Filmic (Narkowicz)
vec3 tonemap_aces(vec3 x) {
	const float a = 2.51;
	const float b = 0.03;
	const float c = 2.43;
	const float d = 0.59;
	const float e = 0.14;
	return clamp((x * (a * x + b)) / (x * (c * x + d) + e), 0.0, 1.0);
}

// AgX (Troy Sobotka / minimalist polynomial approximation)
vec3 agx_default_contrast_approx(vec3 x) {
	vec3 x2 = x * x;
	vec3 x4 = x2 * x2;
	return + 15.5     * x4 * x2
	       - 40.14    * x4 * x
	       + 31.96    * x4
	       - 6.868    * x2 * x
	       + 0.4298   * x2
	       + 0.1191   * x
	       - 0.00232;
}

vec3 tonemap_agx(vec3 val) {
	const mat3 agx_mat = mat3(
		0.842479062253094,  0.0423282422610123, 0.0423756549057051,
		0.0784335999999992, 0.878468636469772,  0.0784336,
		0.0792237451477643, 0.0791661274605434, 0.879142973793104
	);
	const mat3 agx_mat_inv = mat3(
		 1.19687900512017,   -0.0528968517574562, -0.0529716355144438,
		-0.0980208811401368,  1.15190312990417,   -0.0980434501171241,
		-0.0990297440797205, -0.0989611768448433,  1.15107367264116
	);
	const float min_ev = -12.47393;
	const float max_ev = 4.026069;

	val = agx_mat * max(val, vec3(0.0));
	val = clamp(log2(max(val, vec3(1e-6))), min_ev, max_ev);
	val = (val - min_ev) / (max_ev - min_ev);
	val = agx_default_contrast_approx(val);
	val = agx_mat_inv * val;
	// AgX polynomial outputs near-sRGB; convert back to linear so final linear_to_srgb is consistent
	return pow(clamp(val, 0.0, 1.0), vec3(2.2));
}

// Reinhard
vec3 tonemap_reinhard(vec3 x) {
	return x / (vec3(1.0) + x);
}

// Khronos PBR Neutral
vec3 tonemap_neutral(vec3 color) {
	const float start_compression = 0.8 - 0.04;
	const float desaturation = 0.15;

	float x = min(color.r, min(color.g, color.b));
	float offset = x < 0.08 ? x - 6.25 * x * x : 0.04;
	color -= offset;

	float peak = max(color.r, max(color.g, color.b));
	if (peak < start_compression) return max(color, vec3(0.0));

	float d = 1.0 - start_compression;
	float new_peak = 1.0 - d * d / (peak + d - start_compression);
	color *= new_peak / peak;

	float g = 1.0 - 1.0 / (desaturation * (peak - new_peak) + 1.0);
	return clamp(mix(color, vec3(new_peak), g), 0.0, 1.0);
}

// White balance adjustment in linear space
vec3 apply_white_balance(vec3 color, float temperature, float tint) {
	vec3 balance = vec3(
		1.0 + temperature * 0.15 + tint * 0.05,
		1.0 - tint * 0.10,
		1.0 - temperature * 0.15 + tint * 0.05
	);
	return max(color * max(balance, vec3(0.1)), vec3(0.0));
}

// Contrast around mid-grey (0.18) and Rec.709 saturation
vec3 apply_color_grading(vec3 color, float contrast, float saturation) {
	const float mid_grey = 0.18;
	color = max((color - mid_grey) * contrast + mid_grey, vec3(0.0));
	float luma = dot(color, vec3(0.2126, 0.7152, 0.0722));
	color = mix(vec3(luma), color, saturation);
	return max(color, vec3(0.0));
}

// IEC 61966-2-1 exact linear -> sRGB transfer
vec3 linear_to_srgb(vec3 c) {
	c = clamp(c, 0.0, 1.0);
	vec3 lo = c * 12.92;
	vec3 hi = 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055;
	return mix(lo, hi, step(vec3(0.0031308), c));
}

// Interleaved Gradient Noise (Jorge Jimenez 2014) for 8-bit debanding
float interleaved_gradient_noise(vec2 pixel) {
	return fract(52.9829189 * fract(dot(pixel, vec2(0.06711056, 0.00583715))));
}

void main() {
	vec3 color = max(texture(sampler2D(u_textures[nonuniformEXT(pc.hdr_tex_id)], u_samplers[0]), in_uv).rgb, vec3(0.0));

	if (pc.bloom_enabled != 0u && pc.bloom_intensity > 0.0) {
		vec3 bloom = max(texture(sampler2D(u_textures[nonuniformEXT(pc.bloom_tex_id)], u_samplers[0]), in_uv).rgb, vec3(0.0));
		color += bloom * pc.bloom_intensity;
	}

	// Exposure (manual value acts as exposure compensation on top of eye adaptation)
	float exposure = max(pc.exposure, 0.0);
	if (pc.auto_exposure != 0u) {
		exposure *= ExposureState(pc.exposure_state_address).exposure;
	}
	color *= exposure;

	// White balance & Color grading (linear HDR)
	if (abs(pc.temperature) > 1e-4 || abs(pc.tint) > 1e-4) {
		color = apply_white_balance(color, pc.temperature, pc.tint);
	}
	if (abs(pc.contrast - 1.0) > 1e-4 || abs(pc.saturation - 1.0) > 1e-4) {
		color = apply_color_grading(color, pc.contrast, pc.saturation);
	}

	// Tonemapping
	if (pc.tonemapper == 0u) {
		color = tonemap_aces(color);
	} else if (pc.tonemapper == 1u) {
		color = tonemap_agx(color);
	} else if (pc.tonemapper == 2u) {
		color = tonemap_reinhard(color);
	} else if (pc.tonemapper == 3u) {
		color = tonemap_neutral(color);
	} else {
		color = clamp(color, 0.0, 1.0);
	}

	// Vignette
	if (pc.vignette_intensity > 1e-4) {
		vec2 centered = (in_uv - 0.5) * 2.0;
		float dist = length(centered);
		float smooth_edge = max(pc.vignette_smoothness, 0.01);
		float vig = smoothstep(1.0 + smooth_edge, 1.0 - smooth_edge, dist * (0.5 + pc.vignette_intensity * 0.75));
		color *= mix(1.0, vig, clamp(pc.vignette_intensity, 0.0, 1.0));
	}

	// Linear -> sRGB + subtle 8-bit dithering
	color = linear_to_srgb(color);
	float dither = (interleaved_gradient_noise(gl_FragCoord.xy) - 0.5) / 255.0;
	color = clamp(color + vec3(dither), 0.0, 1.0);

	out_color = vec4(color, 1.0);
}
