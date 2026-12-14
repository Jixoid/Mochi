// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın

#version 450
#extension GL_EXT_nonuniform_qualifier : enable

layout(location = 0) in vec2 in_uv;
layout(location = 0) out float out_ao;

layout(set = 0, binding = 0) uniform texture2D u_textures[];
layout(set = 0, binding = 2) uniform sampler u_samplers[];

layout(push_constant) uniform SsaoBlurPushConstants {
	vec2 direction_texel; // (1/w, 0) for H pass, (0, 1/h) for V pass
	uint ssao_tex_id;
	uint depth_tex_id;
} pc;

void main() {
	float center_ao = texture(sampler2D(u_textures[nonuniformEXT(pc.ssao_tex_id)], u_samplers[0]), in_uv).r;
	float center_depth = texture(sampler2D(u_textures[nonuniformEXT(pc.depth_tex_id)], u_samplers[1]), in_uv).r;
	if (center_depth >= 0.99999) {
		out_ao = 1.0;
		return;
	}

	// 9-tap Gaussian weights (radius 4)
	const float weights[5] = float[5](0.227027, 0.1945946, 0.1216216, 0.054054, 0.016216);

	float accum = center_ao * weights[0];
	float w_sum = weights[0];

	// Depth-aware bilateral threshold (tighter in NDC depth to preserve sharp edges)
	const float depth_sigma = 0.0025;

	for (int i = 1; i <= 4; ++i) {
		vec2 off = pc.direction_texel * float(i);

		vec2 uv_p = in_uv + off;
		float dp = texture(sampler2D(u_textures[nonuniformEXT(pc.depth_tex_id)], u_samplers[1]), uv_p).r;
		float aop = texture(sampler2D(u_textures[nonuniformEXT(pc.ssao_tex_id)], u_samplers[0]), uv_p).r;
		float wp = weights[i] * exp(-abs(dp - center_depth) / depth_sigma);
		accum += aop * wp;
		w_sum += wp;

		vec2 uv_n = in_uv - off;
		float dn = texture(sampler2D(u_textures[nonuniformEXT(pc.depth_tex_id)], u_samplers[1]), uv_n).r;
		float aon = texture(sampler2D(u_textures[nonuniformEXT(pc.ssao_tex_id)], u_samplers[0]), uv_n).r;
		float wn = weights[i] * exp(-abs(dn - center_depth) / depth_sigma);
		accum += aon * wn;
		w_sum += wn;
	}

	out_ao = clamp(accum / max(w_sum, 1e-5), 0.0, 1.0);
}
