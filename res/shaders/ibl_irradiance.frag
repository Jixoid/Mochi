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

layout(push_constant) uniform IblIrradiancePushConstants {
	uint env_cubemap_id;
	uint face_index;
	uint _pad0;
	uint _pad1;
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
	vec3 N = face_uv_to_dir(pc.face_index, in_uv);
	vec3 up = abs(N.y) < 0.999 ? vec3(0.0, 1.0, 0.0) : vec3(0.0, 0.0, 1.0);
	vec3 right = normalize(cross(up, N));
	up = normalize(cross(N, right));

	vec3 irradiance = vec3(0.0);
	float sample_delta = 0.05;
	float nr_samples = 0.0;

	for (float phi = 0.0; phi < 2.0 * PI; phi += sample_delta) {
		for (float theta = 0.0; theta < 0.5 * PI; theta += sample_delta) {
			vec3 tangent_sample = vec3(sin(theta) * cos(phi), sin(theta) * sin(phi), cos(theta));
			vec3 sample_vec = tangent_sample.x * right + tangent_sample.y * up + tangent_sample.z * N;

			vec3 c = max(texture(samplerCube(u_cubemaps[nonuniformEXT(pc.env_cubemap_id)], u_samplers[0]), sample_vec).rgb, vec3(0.0));
			c = min(c, vec3(100.0)); // Prevent extreme sun spikes from ringing diffuse irradiance
			irradiance += c * cos(theta) * sin(theta);
			nr_samples += 1.0;
		}
	}

	irradiance = PI * irradiance / max(nr_samples, 1.0);
	out_color = vec4(irradiance, 1.0);
}
