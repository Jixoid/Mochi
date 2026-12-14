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
layout(location = 0) out vec4 out_color;

layout(set = 0, binding = 1) uniform textureCube u_cubemaps[];
layout(set = 0, binding = 2) uniform sampler u_samplers[];

layout(push_constant) uniform IblPrefilterPushConstants {
	uint env_cubemap_id;
	uint face_index;
	float roughness;
	float _pad;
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

float radical_inverse_vdc(uint bits) {
	bits = (bits << 16u) | (bits >> 16u);
	bits = ((bits & 0x55555555u) << 1u) | ((bits & 0xAAAAAAAAu) >> 1u);
	bits = ((bits & 0x33333333u) << 2u) | ((bits & 0xCCCCCCCCu) >> 2u);
	bits = ((bits & 0x0F0F0F0Fu) << 4u) | ((bits & 0xF0F0F0F0u) >> 4u);
	bits = ((bits & 0x00FF00FFu) << 8u) | ((bits & 0xFF00FF00u) >> 8u);
	return float(bits) * 2.3283064365386963e-10;
}

vec2 hammersley(uint i, uint N) {
	return vec2(float(i) / float(N), radical_inverse_vdc(i));
}

vec3 importance_sample_ggx(vec2 Xi, vec3 N, float roughness) {
	float a = roughness * roughness;
	float phi = 2.0 * PI * Xi.x;
	float cos_theta = sqrt((1.0 - Xi.y) / (1.0 + (a * a - 1.0) * Xi.y));
	float sin_theta = sqrt(max(1.0 - cos_theta * cos_theta, 0.0));

	vec3 H;
	H.x = cos(phi) * sin_theta;
	H.y = sin(phi) * sin_theta;
	H.z = cos_theta;

	vec3 up = abs(N.z) < 0.999 ? vec3(0.0, 0.0, 1.0) : vec3(1.0, 0.0, 0.0);
	vec3 tangent = normalize(cross(up, N));
	vec3 bitangent = cross(N, tangent);

	return normalize(tangent * H.x + bitangent * H.y + N * H.z);
}

void main() {
	vec3 N = face_uv_to_dir(pc.face_index, in_uv);
	vec3 R = N;
	vec3 V = R;

	const uint SAMPLE_COUNT = 256u;
	float total_weight = 0.0;
	vec3 prefiltered_color = vec3(0.0);
	float roughness = clamp(pc.roughness, 0.0, 1.0);

	for (uint i = 0u; i < SAMPLE_COUNT; ++i) {
		vec2 Xi = hammersley(i, SAMPLE_COUNT);
		vec3 H = importance_sample_ggx(Xi, N, roughness);
		vec3 L = normalize(2.0 * dot(V, H) * H - V);

		float NdotL = max(dot(N, L), 0.0);
		if (NdotL > 0.0) {
			vec3 sample_col = max(texture(samplerCube(u_cubemaps[nonuniformEXT(pc.env_cubemap_id)], u_samplers[0]), L).rgb, vec3(0.0));
			sample_col = min(sample_col, vec3(500.0));
			prefiltered_color += sample_col * NdotL;
			total_weight += NdotL;
		}
	}

	prefiltered_color /= max(total_weight, 1e-4);
	out_color = vec4(prefiltered_color, 1.0);
}
