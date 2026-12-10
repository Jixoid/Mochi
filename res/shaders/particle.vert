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


struct Particle {
	vec4 position_size; // xyz = world position, w = billboard diameter
	vec4 color;         // linear HDR RGBA
	uint texture_id;    // 0xFFFFFFFF = procedural soft disc
	float soft_fade;    // soft-particle fade distance (0 = hard)
	uint _pad0;
	uint _pad1;
};

layout(buffer_reference, scalar) readonly buffer ParticleBuffer {
	Particle items[];
};

layout(buffer_reference, scalar, row_major) readonly buffer SceneFrameData {
	mat4 view;
	mat4 proj;
	mat4 view_proj;
	mat4 inv_view_proj;
	vec4 camera_position;
};

layout(push_constant, scalar) uniform ParticlePushConstants {
	uvec2 scene_address;
	uvec2 data_address;
	uint depth_tex_id;
	uint flags;
	vec2 inv_screen_size;
} pc;

layout(location = 0) out vec2 out_uv;
layout(location = 1) out vec4 out_color;
layout(location = 2) flat out uint out_texture_id;
layout(location = 3) out float out_view_depth;
layout(location = 4) out float out_soft_fade;
layout(location = 5) out vec3 out_world_pos;


void main() {
	SceneFrameData scene = SceneFrameData(pc.scene_address);
	ParticleBuffer pbuf = ParticleBuffer(pc.data_address);

	uint idx = uint(gl_VertexIndex) / 6u;
	uint corner = uint(gl_VertexIndex) % 6u;
	Particle p = pbuf.items[idx];

	const vec2 offsets[6] = vec2[6](
		vec2(-1.0, -1.0),
		vec2( 1.0, -1.0),
		vec2( 1.0,  1.0),
		vec2(-1.0, -1.0),
		vec2( 1.0,  1.0),
		vec2(-1.0,  1.0)
	);
	vec2 off = offsets[corner];

	// Camera world-space basis from the row_major view matrix
	vec3 cam_right = vec3(scene.view[0][0], scene.view[1][0], scene.view[2][0]);
	vec3 cam_up = vec3(scene.view[0][1], scene.view[1][1], scene.view[2][1]);

	float half_size = p.position_size.w * 0.5;
	vec3 world_pos = p.position_size.xyz + (cam_right * off.x + cam_up * off.y) * half_size;

	out_uv = off;
	out_color = p.color;
	out_texture_id = p.texture_id;
	out_view_depth = -(scene.view * vec4(world_pos, 1.0)).z;
	out_soft_fade = p.soft_fade;
	out_world_pos = world_pos;
	gl_Position = scene.view_proj * vec4(world_pos, 1.0);
}
