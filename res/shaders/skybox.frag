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
layout(location = 0) out vec4 out_color;

layout(set = 0, binding = 1) uniform textureCube u_cubemaps[];
layout(set = 0, binding = 2) uniform sampler u_samplers[];

#include "scene_frame.glsl"
#include "fog.glsl"

layout(push_constant) uniform SkyboxPushConstants {
	uvec2 scene_address;
	uint env_cubemap_id;
	float rotation_rad;
} pc;

vec3 rotate_y(vec3 v, float angle) {
	float c = cos(angle);
	float s = sin(angle);
	return vec3(c * v.x + s * v.z, v.y, -s * v.x + c * v.z);
}

void main() {
	SceneFrameData scene = SceneFrameData(pc.scene_address);

	vec2 ndc = vec2(in_uv.x * 2.0 - 1.0, 1.0 - in_uv.y * 2.0);
	vec4 near_pt = scene.inv_view_proj * vec4(ndc, 0.0, 1.0);
	near_pt /= near_pt.w;
	vec4 far_pt = scene.inv_view_proj * vec4(ndc, 1.0, 1.0);
	far_pt /= far_pt.w;

	vec3 view_dir = normalize(far_pt.xyz - near_pt.xyz);
	vec3 dir = rotate_y(view_dir, pc.rotation_rad);

	vec3 color = max(texture(samplerCube(u_cubemaps[nonuniformEXT(pc.env_cubemap_id)], u_samplers[0]), dir).rgb, vec3(0.0));
	// The sky is treated as lying on the far plane so height fog blends geometry into the horizon
	color = apply_fog(scene, color, scene.camera_position.xyz + view_dir * scene.z_far);
	out_color = vec4(color, 1.0);
}
