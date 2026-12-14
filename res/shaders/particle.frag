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
#extension GL_EXT_buffer_reference : require
#extension GL_EXT_buffer_reference_uvec2 : require
#extension GL_EXT_scalar_block_layout : require


layout(set = 0, binding = 0) uniform texture2D u_textures[];

layout(set = 0, binding = 1) uniform textureCube u_cubemaps[];

layout(set = 0, binding = 2) uniform sampler u_samplers[];

#include "scene_frame.glsl"
#include "fog.glsl"

layout(push_constant, scalar) uniform ParticlePushConstants {
	uvec2 scene_address;
	uvec2 data_address;
	uint depth_tex_id;
	uint flags;
	vec2 inv_screen_size;
} pc;

const uint FLAG_ADDITIVE = 1u;
const uint NO_TEXTURE = 0xFFFFFFFFu;

layout(location = 0) in vec2 in_uv;
layout(location = 1) in vec4 in_color;
layout(location = 2) flat in uint in_texture_id;
layout(location = 3) in float in_view_depth;
layout(location = 4) in float in_soft_fade;
layout(location = 5) in vec3 in_world_pos;

layout(location = 0) out vec4 out_color;


void main() {
	SceneFrameData scene = SceneFrameData(pc.scene_address);

	// Manual depth test + soft fade against the opaque scene depth (standard Z, [0, 1])
	float d = texture(sampler2D(u_textures[nonuniformEXT(pc.depth_tex_id)], u_samplers[1]), gl_FragCoord.xy * pc.inv_screen_size).r;
	float n = scene.z_near;
	float f = scene.z_far;
	float scene_depth = (n * f) / max(f - d * (f - n), 1e-6);
	float depth_diff = scene_depth - in_view_depth;
	if (depth_diff <= 0.0) {
		discard;
	}
	float soft = in_soft_fade > 0.0 ? clamp(depth_diff / in_soft_fade, 0.0, 1.0) : 1.0;

	vec4 tex;
	if (in_texture_id == NO_TEXTURE) {
		float r = length(in_uv);
		float a = 1.0 - smoothstep(0.0, 1.0, r);
		tex = vec4(1.0, 1.0, 1.0, a * a);
	} else {
		vec2 uv = vec2(in_uv.x * 0.5 + 0.5, 0.5 - in_uv.y * 0.5);
		tex = texture(sampler2D(u_textures[nonuniformEXT(in_texture_id)], u_samplers[2]), uv);
	}

	vec4 c = in_color * tex;
	c.a *= soft;
	if (c.a <= 1e-4) {
		discard;
	}

	if ((pc.flags & FLAG_ADDITIVE) != 0u) {
		// Emitted light is only absorbed by the fog, never replaced by its color
		float t = fog_enabled(scene) ? fog_transmittance(scene, in_world_pos) : 1.0;
		out_color = vec4(c.rgb * c.a * t, 0.0);
	} else {
		out_color = vec4(apply_fog(scene, c.rgb, in_world_pos), c.a);
	}
}
