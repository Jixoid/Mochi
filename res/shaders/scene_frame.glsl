// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


// Full per-frame scene data (mirrors `mochi_rendering::SceneFrameData`, 3440 bytes).
// Requires: GL_EXT_buffer_reference, GL_EXT_buffer_reference_uvec2, GL_EXT_scalar_block_layout.

#ifndef MOCHI_SCENE_FRAME_GLSL
#define MOCHI_SCENE_FRAME_GLSL

struct DirectionalLight {
	vec4 direction;
	vec4 color;
};

layout(buffer_reference, scalar, row_major) readonly buffer SceneFrameData {
	mat4 view;
	mat4 proj;
	mat4 view_proj;
	mat4 inv_view_proj;
	vec4 camera_position;
	vec4 ambient_color;
	uvec2 cluster_grid_address;
	uvec2 point_light_index_list_address;
	uvec2 spot_light_index_list_address;
	uvec2 point_lights_address;
	uvec2 spot_lights_address;
	vec2 cluster_screen_size;
	float z_near;
	float z_far;
	uvec4 cluster_dims;
	uint dir_light_count;
	uint point_light_count;
	uint spot_light_count;
	float mip_bias;
	uint _pad1_0;
	uint _pad1_1;
	DirectionalLight dir_lights[4];
	mat4 cascade_view_proj[4][4];
	vec4 cascade_split_depths;
	uvec4 cascade_shadow_ids[4];
	mat4 prev_view_proj;
	vec4 jitter;
	uvec4 ibl_ids;    // x=irradiance_cube_id, y=prefilter_cube_id, z=brdf_lut_tex_id, w=ibl_flags (bit 0 = enabled)
	vec4 ibl_params;  // x=ibl_intensity, y=ibl_max_lod, z=sky_rotation_rad, w=unused
	uvec4 ssao_data;  // x=ssao_tex_id (half res), y=ssao_enabled, z=ssao_depth_tex_id, w=unused
	vec4 fog_params0; // x=density, y=height_falloff, z=base_height, w=start_distance
	vec4 fog_params1; // rgb=color, a=max_opacity
	vec4 fog_params2; // x=enabled, y=use_sky_color, z=sun_scattering, w=unused
	mat4 point_shadow_view_proj[4][6];
	uint point_shadow_ids[4][6];
	uint point_shadow_light_indices[4];
};

#endif
