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
#extension GL_EXT_nonuniform_qualifier : enable

layout(location = 0) in vec2 in_uv;
layout(location = 0) out float out_ao;

layout(set = 0, binding = 0) uniform texture2D u_textures[];
layout(set = 0, binding = 2) uniform sampler u_samplers[];

layout(buffer_reference, scalar, row_major) readonly buffer SceneMatrices {
	mat4 view;
	mat4 proj;
	mat4 view_proj;
	mat4 inv_view_proj;
	vec4 camera_position;
};

layout(push_constant) uniform SsaoPushConstants {
	uvec2 scene_address;
	uint depth_tex_id;
	uint _pad;
	vec2 texel_size;
	float radius;
	float bias;
	float intensity;
	float _pad1;
} pc;

const float PI = 3.14159265359;
const float TWO_PI = 6.28318530718;

vec3 reconstruct_world_pos(SceneMatrices scene, vec2 uv, float depth) {
	vec2 ndc = vec2(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
	vec4 world_h = scene.inv_view_proj * vec4(ndc, depth, 1.0);
	return world_h.xyz / max(abs(world_h.w), 1e-6) * sign(world_h.w);
}

// Reconstruct world-space geometric normal using closer depth neighbors to prevent silhouette halos
vec3 reconstruct_normal(SceneMatrices scene, vec2 uv, vec3 center_pos, float center_depth) {
	vec2 uv_l = uv - vec2(pc.texel_size.x, 0.0);
	vec2 uv_r = uv + vec2(pc.texel_size.x, 0.0);
	vec2 uv_u = uv - vec2(0.0, pc.texel_size.y);
	vec2 uv_d = uv + vec2(0.0, pc.texel_size.y);

	float dl = texture(sampler2D(u_textures[nonuniformEXT(pc.depth_tex_id)], u_samplers[1]), uv_l).r;
	float dr = texture(sampler2D(u_textures[nonuniformEXT(pc.depth_tex_id)], u_samplers[1]), uv_r).r;
	float du = texture(sampler2D(u_textures[nonuniformEXT(pc.depth_tex_id)], u_samplers[1]), uv_u).r;
	float dd = texture(sampler2D(u_textures[nonuniformEXT(pc.depth_tex_id)], u_samplers[1]), uv_d).r;

	vec3 pos_x = abs(dr - center_depth) < abs(dl - center_depth)
		? reconstruct_world_pos(scene, uv_r, dr) - center_pos
		: center_pos - reconstruct_world_pos(scene, uv_l, dl);

	vec3 pos_y = abs(dd - center_depth) < abs(du - center_depth)
		? reconstruct_world_pos(scene, uv_d, dd) - center_pos
		: center_pos - reconstruct_world_pos(scene, uv_u, du);

	vec3 n = cross(pos_y, pos_x);
	float len = length(n);
	if (len < 1e-6) {
		return vec3(0.0, 1.0, 0.0);
	}
	return n / len;
}

float interleaved_gradient_noise(vec2 pixel) {
	return fract(52.9829189 * fract(dot(pixel, vec2(0.06711056, 0.00583715))));
}

void main() {
	float depth = texture(sampler2D(u_textures[nonuniformEXT(pc.depth_tex_id)], u_samplers[1]), in_uv).r;
	if (depth >= 0.99999) {
		out_ao = 1.0;
		return;
	}

	SceneMatrices scene = SceneMatrices(pc.scene_address);
	vec3 pos = reconstruct_world_pos(scene, in_uv, depth);
	vec3 cam_pos = scene.camera_position.xyz;
	vec3 to_cam = cam_pos - pos;
	float center_dist = length(to_cam);
	vec3 V = to_cam / max(center_dist, 1e-5);

	vec3 N = reconstruct_normal(scene, in_uv, pos, depth);
	if (dot(N, V) < 0.0) {
		N = -N;
	}

	// Build tangent basis around N rotated by per-pixel Interleaved Gradient Noise
	vec3 up = abs(N.y) < 0.999 ? vec3(0.0, 1.0, 0.0) : vec3(1.0, 0.0, 0.0);
	vec3 T = normalize(cross(up, N));
	vec3 B = cross(N, T);

	float rot = interleaved_gradient_noise(gl_FragCoord.xy) * TWO_PI;
	float cos_r = cos(rot);
	float sin_r = sin(rot);
	vec3 T_rot = T * cos_r + B * sin_r;
	vec3 B_rot = -T * sin_r + B * cos_r;

	const int SAMPLE_COUNT = 16;
	float radius = max(pc.radius, 0.01);
	float bias = max(pc.bias, 0.001);
	float occlusion = 0.0;

	for (int i = 0; i < SAMPLE_COUNT; ++i) {
		float fi = float(i) + 0.5;
		float u = fi / float(SAMPLE_COUNT);
		// Golden-angle spiral distribution on hemisphere, concentrated closer to center
		float angle = fi * 2.39996323;
		float r_horiz = sqrt(u);
		float z_up = sqrt(max(1.0 - u, 0.05));
		float scale = mix(0.12, 1.0, u * u);

		vec3 hemi_dir = T_rot * (cos(angle) * r_horiz) + B_rot * (sin(angle) * r_horiz) + N * z_up;
		vec3 sample_pos = pos + hemi_dir * (radius * scale);

		vec4 clip = scene.view_proj * vec4(sample_pos, 1.0);
		if (clip.w <= 1e-5) {
			continue;
		}
		vec2 ndc_xy = clip.xy / clip.w;
		vec2 sample_uv = vec2(ndc_xy.x * 0.5 + 0.5, 0.5 - ndc_xy.y * 0.5);
		if (sample_uv.x < 0.0 || sample_uv.x > 1.0 || sample_uv.y < 0.0 || sample_uv.y > 1.0) {
			continue;
		}

		float sample_depth = texture(sampler2D(u_textures[nonuniformEXT(pc.depth_tex_id)], u_samplers[1]), sample_uv).r;
		if (sample_depth >= 0.99999) {
			continue;
		}

		vec3 occluder_pos = reconstruct_world_pos(scene, sample_uv, sample_depth);
		float sample_dist = length(cam_pos - sample_pos);
		float occluder_dist = length(cam_pos - occluder_pos);

		float diff = sample_dist - occluder_dist;
		if (diff > bias) {
			float range_check = smoothstep(0.0, 1.0, radius / max(abs(center_dist - occluder_dist), 1e-4));
			occlusion += range_check;
		}
	}

	float ao = 1.0 - (occlusion / float(SAMPLE_COUNT));
	out_ao = pow(clamp(ao, 0.0, 1.0), max(pc.intensity, 0.01));
}
