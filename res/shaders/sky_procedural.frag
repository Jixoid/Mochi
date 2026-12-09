// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın

#version 450

layout(location = 0) in vec2 in_uv;
layout(location = 0) out vec4 out_color;

layout(push_constant) uniform SkyBakePushConstants {
	vec4 sun_dir_intensity;   // xyz = direction TO sun (normalized), w = sun_intensity
	vec4 sun_color_size;      // xyz = sun color, w = cos(sun_angular_radius)
	vec4 ground_rayleigh;     // xyz = ground albedo (linear), w = rayleigh_scale
	float mie_scale;
	float sky_intensity;
	uint face_index;
	uint _pad;
} pc;

const float PI = 3.14159265359;

vec3 face_uv_to_dir(uint face, vec2 uv) {
	vec2 st = uv * 2.0 - 1.0;
	if (face == 0u) return normalize(vec3( 1.0, -st.y, -st.x)); // +X
	if (face == 1u) return normalize(vec3(-1.0, -st.y,  st.x)); // -X
	if (face == 2u) return normalize(vec3( st.x,  1.0,  st.y)); // +Y
	if (face == 3u) return normalize(vec3( st.x, -1.0, -st.y)); // -Y
	if (face == 4u) return normalize(vec3( st.x, -st.y,  1.0)); // +Z
	return normalize(vec3(-st.x, -st.y, -1.0));                 // -Z
}

void main() {
	vec3 dir = face_uv_to_dir(pc.face_index, in_uv);
	vec3 sun_dir = normalize(pc.sun_dir_intensity.xyz);
	float sun_intensity = pc.sun_dir_intensity.w;
	vec3 sun_color = pc.sun_color_size.rgb;
	float sun_cos_radius = pc.sun_color_size.w;

	// Use helper inline since rayleigh_scale is pc.ground_rayleigh.w
	float y = dir.y;
	float sun_y = sun_dir.y;
	float cos_theta = dot(dir, sun_dir);
	float rayleigh_scale = max(pc.ground_rayleigh.w, 0.05);

	float day_factor = smoothstep(-0.18, 0.25, sun_y);
	float sunset_factor = exp(-abs(sun_y) * 5.5) * smoothstep(-0.22, 0.08, sun_y);

	vec3 zenith_day = vec3(0.08, 0.26, 0.72) * rayleigh_scale;
	vec3 horizon_day = vec3(0.42, 0.62, 0.85) * (0.65 + 0.35 * rayleigh_scale);
	vec3 sunset_horizon = vec3(1.15, 0.42, 0.16);
	vec3 night_zenith = vec3(0.004, 0.007, 0.018);
	vec3 night_horizon = vec3(0.012, 0.018, 0.032);

	vec3 zenith = mix(night_zenith, zenith_day, day_factor);
	vec3 horizon = mix(night_horizon, horizon_day, day_factor);
	horizon = mix(horizon, sunset_horizon, sunset_factor * 0.65);

	float elev = max(y, 0.0);
	float horizon_t = pow(1.0 - elev, 3.2);
	vec3 sky = mix(zenith, horizon, horizon_t);

	float rayleigh_phase = 0.75 * (1.0 + cos_theta * cos_theta);
	sky *= mix(0.85, 1.15, (rayleigh_phase - 0.75) / 0.75);

	const float g = 0.78;
	float g2 = g * g;
	float mie_denom = max(1.0 + g2 - 2.0 * g * cos_theta, 0.02);
	float mie_phase = (1.0 - g2) / (4.0 * PI * pow(mie_denom, 1.5));
	vec3 mie_tint = mix(sun_color, vec3(1.0, 0.62, 0.32), sunset_factor * 0.75);
	float mie_energy = mie_phase * 0.12 * max(pc.mie_scale, 0.0) * (0.2 + 0.8 * day_factor);
	sky += mie_tint * mie_energy * (0.4 + 0.6 * horizon_t);

	if (y < 0.0) {
		float ground_t = smoothstep(0.0, -0.25, y);
		vec3 ground_lit = pc.ground_rayleigh.rgb * (0.15 + 0.85 * max(sun_y, 0.0)) * sun_color + horizon * 0.15;
		sky = mix(horizon, ground_lit, ground_t);
	} else {
		float disc = smoothstep(sun_cos_radius - 0.0008, sun_cos_radius + 0.0004, cos_theta);
		float limb = smoothstep(0.0, 0.04, y);
		sky += sun_color * sun_intensity * disc * limb * day_factor;
	}

	out_color = vec4(max(sky * pc.sky_intensity, vec3(0.0)), 1.0);
}
