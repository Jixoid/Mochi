// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın

#version 450

#extension GL_EXT_buffer_reference : require
#extension GL_EXT_buffer_reference_uvec2 : require
#extension GL_EXT_scalar_block_layout : require
#extension GL_EXT_nonuniform_qualifier : require

layout(location = 0) in vec2 in_uv;
layout(location = 0) out vec4 out_color;

layout(set = 0, binding = 0) uniform texture2D u_textures[];
layout(set = 0, binding = 2) uniform sampler u_samplers[];

layout(buffer_reference, scalar, row_major) readonly buffer SceneMatrices {
	mat4 view;
	mat4 proj;
	mat4 view_proj;
	mat4 inv_view_proj;
	vec4 camera_position;
};

layout(push_constant) uniform DofPushConstants {
	uvec2 scene_address;
	uint color_tex_id;
	uint depth_tex_id;
	vec2 texel_size;
	float focus_distance;
	float aperture;
	float max_blur;
	uint _pad0;
} pc;

float depth_to_distance(SceneMatrices scene, vec2 uv, float depth) {
	if (depth >= 0.9999) {
		return 1000.0;
	}
	vec2 ndc = vec2(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
	vec4 world_h = scene.inv_view_proj * vec4(ndc, depth, 1.0);
	vec3 world_pos = world_h.xyz / max(abs(world_h.w), 1e-6) * sign(world_h.w);
	return length(world_pos - scene.camera_position.xyz);
}

float compute_coc(float dist) {
	return clamp(abs(dist - pc.focus_distance) * pc.aperture / max(dist, 0.1), 0.0, 1.0);
}

void main() {
	vec4 center = texture(sampler2D(u_textures[nonuniformEXT(pc.color_tex_id)], u_samplers[0]), in_uv);
	if (pc.max_blur <= 0.01 || pc.aperture <= 0.0001) {
		out_color = center;
		return;
	}

	SceneMatrices scene = SceneMatrices(pc.scene_address);
	float center_depth = texture(sampler2D(u_textures[nonuniformEXT(pc.depth_tex_id)], u_samplers[1]), in_uv).r;
	float center_dist = depth_to_distance(scene, in_uv, center_depth);
	float center_coc = compute_coc(center_dist);

	if (center_coc <= 0.005) {
		out_color = center;
		return;
	}

	const uint TAP_COUNT = 16u;
	const float GOLDEN_ANGLE = 2.39996323;

	vec3 accum = center.rgb;
	float w_sum = 1.0;
	vec2 radius = pc.texel_size * (center_coc * pc.max_blur);

	for (uint i = 0u; i < TAP_COUNT; ++i) {
		float r = sqrt((float(i) + 0.5) / float(TAP_COUNT));
		float theta = float(i) * GOLDEN_ANGLE;
		vec2 offset = vec2(cos(theta), sin(theta)) * r * radius;
		vec2 sample_uv = clamp(in_uv + offset, vec2(0.001), vec2(0.999));

		float sample_depth = texture(sampler2D(u_textures[nonuniformEXT(pc.depth_tex_id)], u_samplers[1]), sample_uv).r;
		float sample_dist = depth_to_distance(scene, sample_uv, sample_depth);
		float sample_coc = compute_coc(sample_dist);

		float w = (sample_coc >= center_coc) ? 1.0 : sample_coc;
		vec3 s = texture(sampler2D(u_textures[nonuniformEXT(pc.color_tex_id)], u_samplers[0]), sample_uv).rgb;
		accum += s * w;
		w_sum += w;
	}

	out_color = vec4(accum / max(w_sum, 1e-5), center.a);
}
