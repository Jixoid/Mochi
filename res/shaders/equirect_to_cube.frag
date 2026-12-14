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

layout(set = 0, binding = 0) uniform texture2D u_textures[];
layout(set = 0, binding = 2) uniform sampler u_samplers[];

layout(push_constant) uniform EquirectToCubePushConstants {
	uint equirect_tex_id;
	uint face_index;
	float sky_intensity;
	float _pad;
} pc;

const float PI = 3.14159265359;
const float TWO_PI = 6.28318530718;

vec3 face_uv_to_dir(uint face, vec2 uv) {
	vec2 st = uv * 2.0 - 1.0;
	if (face == 0u) return normalize(vec3( 1.0, -st.y, -st.x)); // +X
	if (face == 1u) return normalize(vec3(-1.0, -st.y,  st.x)); // -X
	if (face == 2u) return normalize(vec3( st.x,  1.0,  st.y)); // +Y
	if (face == 3u) return normalize(vec3( st.x, -1.0, -st.y)); // -Y
	if (face == 4u) return normalize(vec3( st.x, -st.y,  1.0)); // +Z
	return normalize(vec3(-st.x, -st.y, -1.0));                 // -Z
}

vec2 dir_to_equirect_uv(vec3 dir) {
	float u = atan(dir.z, dir.x) / TWO_PI + 0.5;
	float v = acos(clamp(dir.y, -1.0, 1.0)) / PI;
	return vec2(u, v);
}

void main() {
	vec3 dir = face_uv_to_dir(pc.face_index, in_uv);
	vec2 eq_uv = dir_to_equirect_uv(dir);
	vec3 color = max(texture(sampler2D(u_textures[nonuniformEXT(pc.equirect_tex_id)], u_samplers[0]), eq_uv).rgb, vec3(0.0));
	color = min(color * pc.sky_intensity, vec3(65504.0));
	out_color = vec4(color, 1.0);
}
