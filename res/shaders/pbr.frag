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
#extension GL_EXT_samplerless_texture_functions : require


layout(set = 0, binding = 0) uniform texture2D u_textures[];
layout(set = 0, binding = 1) uniform textureCube u_cubemaps[];
layout(set = 0, binding = 2) uniform sampler u_samplers[];

#include "scene_frame.glsl"
#include "fog.glsl"


struct PointLight {
	vec4 position;
	vec4 color;
};

struct SpotLight {
	vec4 position_radius;
	vec4 color_intensity;
	vec4 direction_cos_inner;
	vec4 params;
	mat4 shadow_view_proj;
};

struct ClusterRecord {
	uint point_offset;
	uint point_count;
	uint spot_offset;
	uint spot_count;
};

layout(buffer_reference, scalar) readonly buffer ClusterGridBuffer {
	ClusterRecord records[];
};

layout(buffer_reference, scalar) readonly buffer LightIndexBuffer {
	uint indices[];
};

layout(buffer_reference, scalar) readonly buffer PointLightBuffer {
	PointLight lights[];
};

layout(buffer_reference, scalar, row_major) readonly buffer SpotLightBuffer {
	SpotLight lights[];
};

struct PbrMaterialData {
	vec4 base_color;
	vec4 emissive;
	float roughness;
	float metallic;
	float normal_scale;
	float occlusion;
	float alpha_cutoff;
	uint albedo_texture_id;
	uint normal_texture_id;
	uint orm_texture_id;
	uint emissive_texture_id;
	uint _pad0;
	uint _pad1;
	uint _pad2;
};

layout(buffer_reference, scalar) readonly buffer MaterialDataBuffer {
	PbrMaterialData materials[];
};

layout(push_constant, scalar) uniform PushConstants {
	uvec2 scene_address;
	uvec2 vertex_address;
	uvec2 material_address;
	uvec2 instance_address;
	uint material_id;
	uint flags;
} pc;

layout(location = 0) in vec3 in_world_pos;
layout(location = 1) in vec3 in_normal;
layout(location = 2) in vec4 in_color;
layout(location = 3) in vec2 in_uv;
layout(location = 4) in vec4 in_tangent;

layout(location = 0) out vec4 out_color;

const float PI = 3.14159265359;


// AO is computed at half resolution: the 2x2 footprint is weighted by depth similarity so occlusion
// does not bleed across silhouettes. `depth_fw` must come from uniform control flow.
float sample_ssao_upsampled(SceneFrameData scene, vec3 frag, float depth_fw) {
	uint ao_id = scene.ssao_data.x;
	uint depth_id = scene.ssao_data.z;
	ivec2 size = textureSize(u_textures[nonuniformEXT(ao_id)], 0);
	vec2 p = frag.xy * vec2(size) / max(scene.cluster_screen_size, vec2(1.0)) - 0.5;
	ivec2 base = ivec2(floor(p));
	vec2 f = fract(p);
	float sigma = max(4.0 * depth_fw, 1e-6);

	float sum = 0.0;
	float w_sum = 0.0;
	for (int j = 0; j < 2; ++j) {
		for (int i = 0; i < 2; ++i) {
			ivec2 c = clamp(base + ivec2(i, j), ivec2(0), size - 1);
			float bw = (i == 0 ? 1.0 - f.x : f.x) * (j == 0 ? 1.0 - f.y : f.y);
			float d = texelFetch(u_textures[nonuniformEXT(depth_id)], c, 0).r;
			float w = bw * (exp(-abs(d - frag.z) / sigma) + 1e-3);
			sum += texelFetch(u_textures[nonuniformEXT(ao_id)], c, 0).r * w;
			w_sum += w;
		}
	}
	return sum / max(w_sum, 1e-6);
}

float distribution_ggx(vec3 N, vec3 H, float roughness) {
	float a = roughness * roughness;
	float a2 = a * a;
	float NdotH = max(dot(N, H), 0.0);
	float denom = (NdotH * NdotH * (a2 - 1.0) + 1.0);
	return a2 / (PI * denom * denom);
}

float geometry_schlick_ggx(float NdotV, float roughness) {
	float r = roughness + 1.0;
	float k = (r * r) / 8.0;
	return NdotV / (NdotV * (1.0 - k) + k);
}

float geometry_smith(vec3 N, vec3 V, vec3 L, float roughness) {
	float NdotV = max(dot(N, V), 0.0);
	float NdotL = max(dot(N, L), 0.0);
	float ggx2 = geometry_schlick_ggx(NdotV, roughness);
	float ggx1 = geometry_schlick_ggx(NdotL, roughness);
	return ggx1 * ggx2;
}

vec3 fresnel_schlick(float cos_theta, vec3 F0) {
	return F0 + (1.0 - F0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

vec3 fresnel_schlick_roughness(float cos_theta, vec3 F0, float roughness) {
	return F0 + (max(vec3(1.0 - roughness), F0) - F0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

vec3 rotate_y(vec3 v, float angle) {
	float c = cos(angle);
	float s = sin(angle);
	return vec3(c * v.x + s * v.z, v.y, -s * v.x + c * v.z);
}

float sample_shadow_bilinear(uint tex_id, vec2 uv, float current_depth, float bias, vec2 tex_size) {
	vec2 texel_pos = uv * tex_size - 0.5;
	vec2 base_coord = floor(texel_pos);
	vec2 f = fract(texel_pos);

	// One gather at the shared corner returns the 2x2 footprint: (x, y, z, w) = (01, 11, 10, 00).
	vec4 d = textureGather(sampler2D(u_textures[nonuniformEXT(tex_id)], u_samplers[3]), (base_coord + 1.0) / tex_size, 0);
	float d00 = d.w;
	float d10 = d.z;
	float d01 = d.x;
	float d11 = d.y;

	float s00 = (current_depth - bias > d00) ? 0.0 : 1.0;
	float s10 = (current_depth - bias > d10) ? 0.0 : 1.0;
	float s01 = (current_depth - bias > d01) ? 0.0 : 1.0;
	float s11 = (current_depth - bias > d11) ? 0.0 : 1.0;

	return mix(mix(s00, s10, f.x), mix(s01, s11, f.x), f.y);
}

float sample_single_cascade_shadow(uvec2 scene_address, uint light_idx, int cascade_idx, vec3 world_pos, vec3 N) {
	SceneFrameData scene = SceneFrameData(scene_address);
	uint shadow_tex_id = scene.cascade_shadow_ids[light_idx][cascade_idx];
	if (shadow_tex_id == 0u) {
		return 1.0;
	}

	vec3 L = normalize(-scene.dir_lights[light_idx].direction.xyz);
	float NdotL = max(dot(N, L), 0.0);

	// Normal offset bias scaled by cascade index to eliminate shadow acne
	float normal_bias = 0.005 * float(cascade_idx + 1);
	vec3 biased_pos = world_pos + N * normal_bias;

	vec4 shadow_clip = scene.cascade_view_proj[light_idx][cascade_idx] * vec4(biased_pos, 1.0);
	vec3 proj_coords = shadow_clip.xyz / shadow_clip.w;

	vec2 shadow_uv = vec2(proj_coords.x * 0.5 + 0.5, 0.5 - proj_coords.y * 0.5);
	float current_depth = proj_coords.z;

	if (current_depth > 1.0 || current_depth < 0.0 || shadow_uv.x < 0.0 || shadow_uv.x > 1.0 || shadow_uv.y < 0.0 || shadow_uv.y > 1.0) {
		return 1.0;
	}

	float bias = max(0.0002, 0.0008 * (1.0 - NdotL)) * float(cascade_idx + 1);
	vec2 inv_size = vec2(1.0 / 2048.0);

	// 4-tap bilinear PCF filter (equivalent to continuous 16-tap filtered shadow)
	float shadow = 0.0;
	shadow += sample_shadow_bilinear(shadow_tex_id, shadow_uv + vec2(-0.75, -0.75) * inv_size, current_depth, bias, vec2(2048.0));
	shadow += sample_shadow_bilinear(shadow_tex_id, shadow_uv + vec2( 0.75, -0.75) * inv_size, current_depth, bias, vec2(2048.0));
	shadow += sample_shadow_bilinear(shadow_tex_id, shadow_uv + vec2(-0.75,  0.75) * inv_size, current_depth, bias, vec2(2048.0));
	shadow += sample_shadow_bilinear(shadow_tex_id, shadow_uv + vec2( 0.75,  0.75) * inv_size, current_depth, bias, vec2(2048.0));

	return shadow * 0.25;
}

float evaluate_csm_shadow(uvec2 scene_address, uint light_idx, vec3 world_pos, vec3 N, float view_z) {
	SceneFrameData scene = SceneFrameData(scene_address);
	int cascade_idx = -1;
	for (int c = 0; c < 4; ++c) {
		if (view_z < scene.cascade_split_depths[c]) {
			cascade_idx = c;
			break;
		}
	}
	if (cascade_idx < 0) {
		return 1.0;
	}

	float shadow = sample_single_cascade_shadow(scene_address, light_idx, cascade_idx, world_pos, N);

	// Smooth blend across cascade boundaries (last 15% of the cascade range) to eliminate popping
	float split_val = scene.cascade_split_depths[cascade_idx];
	float blend_start = split_val * 0.85;
	if (cascade_idx < 3 && view_z > blend_start) {
		float blend_factor = clamp((view_z - blend_start) / (split_val - blend_start), 0.0, 1.0);
		float next_shadow = sample_single_cascade_shadow(scene_address, light_idx, cascade_idx + 1, world_pos, N);
		shadow = mix(shadow, next_shadow, blend_factor);
	}

	return shadow;
}

float evaluate_spot_shadow(SpotLight spot, vec3 world_pos, vec3 N) {
	uint shadow_tex_id = floatBitsToUint(spot.params.z);
	if (shadow_tex_id == 0u) {
		return 1.0;
	}

	vec3 light_vec = spot.position_radius.xyz - world_pos;
	vec3 L = normalize(light_vec);
	float NdotL = max(dot(N, L), 0.0);

	// Slope-scaled normal offset bias to eliminate shadow acne
	float normal_bias = max(0.005, 0.02 * (1.0 - NdotL));
	vec3 biased_pos = world_pos + N * normal_bias;

	vec4 shadow_clip = spot.shadow_view_proj * vec4(biased_pos, 1.0);
	if (shadow_clip.w <= 0.001) {
		return 0.0;
	}

	vec3 proj_coords = shadow_clip.xyz / shadow_clip.w;
	vec2 shadow_uv = vec2(proj_coords.x * 0.5 + 0.5, 0.5 - proj_coords.y * 0.5);
	float current_depth = proj_coords.z;

	if (current_depth > 1.0 || current_depth < 0.0 || shadow_uv.x < 0.0 || shadow_uv.x > 1.0 || shadow_uv.y < 0.0 || shadow_uv.y > 1.0) {
		return 1.0;
	}

	float bias = max(0.0002, 0.0012 * (1.0 - NdotL));
	vec2 inv_size = vec2(1.0 / 1024.0);

	// 4-tap bilinear PCF filter (equivalent to continuous 16-tap filtered shadow)
	float shadow = 0.0;
	shadow += sample_shadow_bilinear(shadow_tex_id, shadow_uv + vec2(-0.75, -0.75) * inv_size, current_depth, bias, vec2(1024.0));
	shadow += sample_shadow_bilinear(shadow_tex_id, shadow_uv + vec2( 0.75, -0.75) * inv_size, current_depth, bias, vec2(1024.0));
	shadow += sample_shadow_bilinear(shadow_tex_id, shadow_uv + vec2(-0.75,  0.75) * inv_size, current_depth, bias, vec2(1024.0));
	shadow += sample_shadow_bilinear(shadow_tex_id, shadow_uv + vec2( 0.75,  0.75) * inv_size, current_depth, bias, vec2(1024.0));

	return shadow * 0.25;
}

uint select_cube_face(vec3 d) {
	vec3 a = abs(d);
	if (a.x >= a.y && a.x >= a.z) {
		return (d.x >= 0.0) ? 0u : 1u;
	} else if (a.y >= a.x && a.y >= a.z) {
		return (d.y >= 0.0) ? 2u : 3u;
	} else {
		return (d.z >= 0.0) ? 4u : 5u;
	}
}

float evaluate_point_shadow(SceneFrameData scene, uint slot, vec3 light_pos, vec3 world_pos, vec3 N) {
	vec3 light_vec = light_pos - world_pos;
	vec3 L = normalize(light_vec);
	float NdotL = max(dot(N, L), 0.0);

	float normal_bias = max(0.008, 0.03 * (1.0 - NdotL));
	vec3 biased_pos = world_pos + N * normal_bias;

	vec3 from_light = biased_pos - light_pos;
	uint face = select_cube_face(from_light);
	uint shadow_tex_id = scene.point_shadow_ids[slot][face];
	if (shadow_tex_id == 0u) {
		return 1.0;
	}

	vec4 shadow_clip = scene.point_shadow_view_proj[slot][face] * vec4(biased_pos, 1.0);
	if (shadow_clip.w <= 0.001) {
		return 1.0;
	}

	vec3 proj_coords = shadow_clip.xyz / shadow_clip.w;
	vec2 shadow_uv = vec2(proj_coords.x * 0.5 + 0.5, 0.5 - proj_coords.y * 0.5);
	float current_depth = proj_coords.z;
	if (current_depth > 1.0 || current_depth < 0.0) {
		return 1.0;
	}

	float bias = max(0.0004, 0.002 * (1.0 - NdotL));
	vec2 inv_size = vec2(1.0 / 512.0);
	float shadow = 0.0;
	shadow += sample_shadow_bilinear(shadow_tex_id, shadow_uv + vec2(-0.75, -0.75) * inv_size, current_depth, bias, vec2(512.0));
	shadow += sample_shadow_bilinear(shadow_tex_id, shadow_uv + vec2( 0.75, -0.75) * inv_size, current_depth, bias, vec2(512.0));
	shadow += sample_shadow_bilinear(shadow_tex_id, shadow_uv + vec2(-0.75,  0.75) * inv_size, current_depth, bias, vec2(512.0));
	shadow += sample_shadow_bilinear(shadow_tex_id, shadow_uv + vec2( 0.75,  0.75) * inv_size, current_depth, bias, vec2(512.0));
	return shadow * 0.25;
}


void main() {
	SceneFrameData scene = SceneFrameData(pc.scene_address);
	MaterialDataBuffer mat_buf = MaterialDataBuffer(pc.material_address);
	PbrMaterialData mat = mat_buf.materials[pc.material_id];

	vec4 albedo = mat.base_color * in_color;
	if (mat.albedo_texture_id != 0xFFFFFFFFu) {
		vec4 tex_albedo = texture(sampler2D(u_textures[nonuniformEXT(mat.albedo_texture_id)], u_samplers[2]), in_uv, scene.mip_bias);
		albedo *= tex_albedo;
	}

	if (mat.alpha_cutoff > 0.001 && albedo.a < mat.alpha_cutoff) {
		discard;
	}

	float metallic = clamp(mat.metallic, 0.0, 1.0);
	float roughness = clamp(mat.roughness, 0.04, 1.0);
	float occlusion = mat.occlusion;

	if (mat.orm_texture_id != 0xFFFFFFFFu) {
		vec3 orm = texture(sampler2D(u_textures[nonuniformEXT(mat.orm_texture_id)], u_samplers[2]), in_uv, scene.mip_bias).rgb;
		occlusion *= orm.r;
		roughness *= orm.g;
		metallic *= orm.b;
		roughness = clamp(roughness, 0.04, 1.0);
		metallic = clamp(metallic, 0.0, 1.0);
	}

	vec3 N = normalize(in_normal);
	if (mat.normal_texture_id != 0xFFFFFFFFu && length(in_tangent.xyz) > 0.001) {
		vec3 T = normalize(in_tangent.xyz);
		T = normalize(T - dot(T, N) * N);
		vec3 B = cross(N, T) * in_tangent.w;
		mat3 TBN = mat3(T, B, N);

		vec3 raw_normal = texture(sampler2D(u_textures[nonuniformEXT(mat.normal_texture_id)], u_samplers[2]), in_uv, scene.mip_bias).rgb * 2.0 - 1.0;
		raw_normal.xy *= mat.normal_scale;
		N = normalize(TBN * raw_normal);
	}

	vec4 view_pos = scene.view * vec4(in_world_pos, 1.0);
	float view_z = -view_pos.z;

	vec3 V = normalize(scene.camera_position.xyz - in_world_pos);

	vec3 F0 = vec3(0.04);
	F0 = mix(F0, albedo.rgb, metallic);

	vec3 Lo = vec3(0.0);

	// Evaluate Directional Lights
	uint dir_count = min(scene.dir_light_count, 4u);
	for (uint i = 0u; i < dir_count; ++i) {
		vec3 L = normalize(-scene.dir_lights[i].direction.xyz);
		vec3 H = normalize(V + L);
		vec3 radiance = scene.dir_lights[i].color.rgb * scene.dir_lights[i].color.w;

		float NDF = distribution_ggx(N, H, roughness);
		float G = geometry_smith(N, V, L, roughness);
		vec3 F = fresnel_schlick(max(dot(H, V), 0.0), F0);

		vec3 numerator = NDF * G * F;
		float denominator = 4.0 * max(dot(N, V), 0.0) * max(dot(N, L), 0.0) + 0.0001;
		vec3 specular = numerator / denominator;

		vec3 kS = F;
		vec3 kD = (vec3(1.0) - kS) * (1.0 - metallic);
		float is_trans = step(albedo.a, 0.999);
		vec3 kD_eff = mix(kD, kD * albedo.a, is_trans);

		float NdotL = max(dot(N, L), 0.0);

		float shadow_factor = 1.0;
		if (scene.dir_lights[i].direction.w > 0.5) {
			shadow_factor = evaluate_csm_shadow(pc.scene_address, i, in_world_pos, N, view_z);
		}

		Lo += (kD_eff * albedo.rgb / PI + specular) * radiance * NdotL * shadow_factor;
	}

	// Evaluate Clustered Point & Spot Lights
	if ((scene.cluster_grid_address.x | scene.cluster_grid_address.y) != 0u) {
		ClusterGridBuffer cluster_grid = ClusterGridBuffer(scene.cluster_grid_address);

		// Calculate tile X and Y
		uint tile_x = uint(gl_FragCoord.x * float(scene.cluster_dims.x) / scene.cluster_screen_size.x);
		uint tile_y = uint(gl_FragCoord.y * float(scene.cluster_dims.y) / scene.cluster_screen_size.y);
		tile_x = min(tile_x, scene.cluster_dims.x - 1u);
		tile_y = min(tile_y, scene.cluster_dims.y - 1u);

		// Calculate slice Z
		uint slice_z = 0u;
		if (view_z > scene.z_near && scene.z_far > scene.z_near) {
			float log_ratio = float(scene.cluster_dims.z) / log(scene.z_far / scene.z_near);
			slice_z = uint(max(0.0, floor(log(view_z / scene.z_near) * log_ratio)));
			slice_z = min(slice_z, scene.cluster_dims.z - 1u);
		}

		uint cluster_idx = tile_x + tile_y * scene.cluster_dims.x + slice_z * (scene.cluster_dims.x * scene.cluster_dims.y);
		ClusterRecord record = cluster_grid.records[cluster_idx];

		// A. Clustered Point Lights
		if ((scene.point_lights_address.x | scene.point_lights_address.y) != 0u
			&& (scene.point_light_index_list_address.x | scene.point_light_index_list_address.y) != 0u
			&& record.point_count > 0) {
			PointLightBuffer pt_buf = PointLightBuffer(scene.point_lights_address);
			LightIndexBuffer pt_idx_list = LightIndexBuffer(scene.point_light_index_list_address);
			uint pt_count = min(record.point_count, scene.cluster_dims.w);

			for (uint i = 0u; i < pt_count; ++i) {
				uint light_idx = pt_idx_list.indices[record.point_offset + i];
				if (light_idx >= scene.point_light_count) continue;

				PointLight pl = pt_buf.lights[light_idx];
				vec3 light_vec = pl.position.xyz - in_world_pos;
				float distance = length(light_vec);
				float radius = pl.position.w;

				if (distance > radius) continue;

				vec3 L = normalize(light_vec);
				vec3 H = normalize(V + L);

				float atten = clamp(1.0 - pow(distance / radius, 4.0), 0.0, 1.0);
				atten = (atten * atten) / (distance * distance + 1.0);

				vec3 radiance = pl.color.rgb * pl.color.w * atten;

				for (uint s = 0u; s < 4u; ++s) {
					if (scene.point_shadow_light_indices[s] == light_idx) {
						radiance *= evaluate_point_shadow(scene, s, pl.position.xyz, in_world_pos, N);
						break;
					}
				}

				float NDF = distribution_ggx(N, H, roughness);
				float G = geometry_smith(N, V, L, roughness);
				vec3 F = fresnel_schlick(max(dot(H, V), 0.0), F0);

				vec3 numerator = NDF * G * F;
				float denominator = 4.0 * max(dot(N, V), 0.0) * max(dot(N, L), 0.0) + 0.0001;
				vec3 specular = numerator / denominator;

				vec3 kS = F;
				vec3 kD = (vec3(1.0) - kS) * (1.0 - metallic);
				float is_trans = step(albedo.a, 0.999);
				vec3 kD_eff = mix(kD, kD * albedo.a, is_trans);

				float NdotL = max(dot(N, L), 0.0);
				Lo += (kD_eff * albedo.rgb / PI + specular) * radiance * NdotL;
			}
		}

		// B. Clustered Spot Lights
		if ((scene.spot_lights_address.x | scene.spot_lights_address.y) != 0u
			&& (scene.spot_light_index_list_address.x | scene.spot_light_index_list_address.y) != 0u
			&& record.spot_count > 0) {
			SpotLightBuffer spot_buf = SpotLightBuffer(scene.spot_lights_address);
			LightIndexBuffer spot_idx_list = LightIndexBuffer(scene.spot_light_index_list_address);
			uint spot_count = min(record.spot_count, 64u);

			for (uint i = 0u; i < spot_count; ++i) {
				uint light_idx = spot_idx_list.indices[record.spot_offset + i];
				if (light_idx >= scene.spot_light_count) continue;

				SpotLight spot = spot_buf.lights[light_idx];
				vec3 light_vec = spot.position_radius.xyz - in_world_pos;
				float distance = length(light_vec);
				float radius = spot.position_radius.w;

				if (distance > radius) continue;

				vec3 L = normalize(light_vec);

				// Angular cutoff (light shines in spot.direction_cos_inner.xyz)
				float cos_theta = dot(-L, spot.direction_cos_inner.xyz);
				float cos_inner = spot.direction_cos_inner.w;
				float cos_outer = spot.params.x;

				if (cos_theta < cos_outer) continue;

				float epsilon = max(0.0001, cos_inner - cos_outer);
				float spot_atten = clamp((cos_theta - cos_outer) / epsilon, 0.0, 1.0);
				spot_atten = spot_atten * spot_atten;

				// Distance attenuation
				float dist_atten = clamp(1.0 - pow(distance / radius, 4.0), 0.0, 1.0);
				dist_atten = (dist_atten * dist_atten) / (distance * distance + 1.0);

				vec3 radiance = spot.color_intensity.rgb * spot.color_intensity.w * dist_atten * spot_atten;

				if (spot.params.y > 0.5) {
					float shadow = evaluate_spot_shadow(spot, in_world_pos, N);
					radiance *= shadow;
				}

				vec3 H = normalize(V + L);
				float NDF = distribution_ggx(N, H, roughness);
				float G = geometry_smith(N, V, L, roughness);
				vec3 F = fresnel_schlick(max(dot(H, V), 0.0), F0);

				vec3 numerator = NDF * G * F;
				float denominator = 4.0 * max(dot(N, V), 0.0) * max(dot(N, L), 0.0) + 0.0001;
				vec3 specular = numerator / denominator;

				vec3 kS = F;
				vec3 kD = (vec3(1.0) - kS) * (1.0 - metallic);
				float is_trans = step(albedo.a, 0.999);
				vec3 kD_eff = mix(kD, kD * albedo.a, is_trans);

				float NdotL = max(dot(N, L), 0.0);
				Lo += (kD_eff * albedo.rgb / PI + specular) * radiance * NdotL;
			}
		}
	}

	vec3 emissive = mat.emissive.rgb * mat.emissive.w;
	if (mat.emissive_texture_id != 0xFFFFFFFFu) {
		vec3 tex_emissive = texture(sampler2D(u_textures[nonuniformEXT(mat.emissive_texture_id)], u_samplers[2]), in_uv, scene.mip_bias).rgb;
		emissive *= tex_emissive;
	}

	float is_trans = step(albedo.a, 0.999);
	float NdotV = max(dot(N, V), 0.0);
	float effective_occlusion = occlusion;
	float depth_fw = fwidth(gl_FragCoord.z);
	if (scene.ssao_data.y != 0u && is_trans < 0.5) {
		effective_occlusion *= sample_ssao_upsampled(scene, gl_FragCoord.xyz, depth_fw);
	}
	vec3 ambient;
	if ((scene.ibl_ids.w & 1u) != 0u) {
		vec3 F_ibl = fresnel_schlick_roughness(NdotV, F0, roughness);
		vec3 kS_ibl = F_ibl;
		vec3 kD_ibl = (vec3(1.0) - kS_ibl) * (1.0 - metallic);
		vec3 kD_ibl_eff = mix(kD_ibl, kD_ibl * albedo.a, is_trans);

		float rot = scene.ibl_params.z;
		vec3 N_env = rotate_y(N, rot);
		vec3 R_env = rotate_y(reflect(-V, N), rot);

		vec3 irradiance = max(texture(samplerCube(u_cubemaps[nonuniformEXT(scene.ibl_ids.x)], u_samplers[0]), N_env).rgb, vec3(0.0));
		vec3 diffuse_ibl = irradiance * albedo.rgb;

		float lod = roughness * scene.ibl_params.y;
		vec3 prefiltered = max(textureLod(samplerCube(u_cubemaps[nonuniformEXT(scene.ibl_ids.y)], u_samplers[0]), R_env, lod).rgb, vec3(0.0));
		vec2 brdf = texture(sampler2D(u_textures[nonuniformEXT(scene.ibl_ids.z)], u_samplers[0]), vec2(NdotV, roughness)).rg;
		vec3 specular_ibl = prefiltered * (F_ibl * brdf.x + brdf.y);

		ambient = (kD_ibl_eff * diffuse_ibl + specular_ibl) * effective_occlusion * scene.ibl_params.x;
	} else {
		ambient = scene.ambient_color.rgb * albedo.rgb * effective_occlusion * mix(1.0, albedo.a, is_trans);
	}
	vec3 color = max(ambient + Lo + emissive, vec3(0.0));

	float fresnel_factor = pow(1.0 - NdotV, 5.0);
	float final_alpha = mix(albedo.a, clamp(albedo.a + (1.0 - albedo.a) * fresnel_factor * (1.0 - roughness), 0.0, 1.0), is_trans);

	color = apply_fog(scene, color, in_world_pos);

	out_color = vec4(color, final_alpha);
}
