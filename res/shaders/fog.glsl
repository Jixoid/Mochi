// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


// Exponential height fog (analytic ray integral, UE-style).
// Requires: scene_frame.glsl, `layout(set = 0, binding = 1) uniform textureCube u_cubemaps[]`,
// and `layout(set = 0, binding = 2) uniform sampler u_samplers[]` (+ GL_EXT_nonuniform_qualifier).

#ifndef MOCHI_FOG_GLSL
#define MOCHI_FOG_GLSL

bool fog_enabled(SceneFrameData scene) {
	return scene.fog_params2.x > 0.5;
}

// Transmittance along the camera ray to `world_pos` (1 = no fog).
float fog_transmittance(SceneFrameData scene, vec3 world_pos) {
	vec4 p0 = scene.fog_params0;
	vec3 cam = scene.camera_position.xyz;
	vec3 ray = world_pos - cam;
	float dist = length(ray);
	if (dist <= p0.w || dist < 1e-4) {
		return 1.0;
	}

	vec3 dir = ray / dist;
	vec3 start = cam + dir * p0.w;
	float len = dist - p0.w;

	// density(h) = d * exp(-falloff * (h - base)); exponent clamped against overflow below the base height
	float falloff = p0.y;
	float density_start = p0.x * exp(min(-falloff * (start.y - p0.z), 80.0));
	float k = falloff * (world_pos.y - start.y);
	float height_term = abs(k) > 1e-4 ? (1.0 - exp(min(-k, 80.0))) / k : 1.0;
	float optical_depth = max(density_start * len * height_term, 0.0);

	return max(exp(-optical_depth), 1.0 - scene.fog_params1.a);
}

// Inscattered fog color seen along `view_dir` (normalized, world space).
vec3 fog_inscatter(SceneFrameData scene, vec3 view_dir) {
	vec3 color = scene.fog_params1.rgb;

	if (scene.fog_params2.y > 0.5 && (scene.ibl_ids.w & 1u) != 0u) {
		float rot = scene.ibl_params.z;
		float c = cos(rot);
		float s = sin(rot);
		vec3 d = vec3(c * view_dir.x + s * view_dir.z, view_dir.y, -s * view_dir.x + c * view_dir.z);
		// Keep the lookup near the horizon so fog does not pick up the zenith/ground colors
		d.y = clamp(d.y, -0.1, 0.25);
		vec3 sky = textureLod(samplerCube(u_cubemaps[nonuniformEXT(scene.ibl_ids.y)], u_samplers[0]), normalize(d), scene.ibl_params.y).rgb;
		color *= max(sky, vec3(0.0)) * scene.ibl_params.x;
	}

	if (scene.fog_params2.z > 0.0 && scene.dir_light_count > 0u) {
		vec3 to_sun = -normalize(scene.dir_lights[0].direction.xyz);
		float lobe = pow(max(dot(view_dir, to_sun), 0.0), 8.0);
		color += scene.dir_lights[0].color.rgb * scene.dir_lights[0].color.a * lobe * scene.fog_params2.z * scene.fog_params1.rgb;
	}

	return color;
}

// Applies fog to an opaque / alpha-blended surface color at `world_pos`.
vec3 apply_fog(SceneFrameData scene, vec3 color, vec3 world_pos) {
	if (!fog_enabled(scene)) {
		return color;
	}
	float t = fog_transmittance(scene, world_pos);
	vec3 view_dir = normalize(world_pos - scene.camera_position.xyz);
	return mix(fog_inscatter(scene, view_dir), color, t);
}

#endif
