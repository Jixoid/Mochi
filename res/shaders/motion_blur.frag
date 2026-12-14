// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


#version 450

#extension GL_EXT_nonuniform_qualifier : require


layout(location = 0) in vec2 in_uv;
layout(location = 0) out vec4 out_color;

layout(set = 0, binding = 0) uniform texture2D u_textures[];
layout(set = 0, binding = 2) uniform sampler u_samplers[];

layout(push_constant) uniform MotionBlurPushConstants {
	uint color_tex_id;
	uint velocity_tex_id;
	uint depth_tex_id;
	uint sample_count;
	float intensity;
	float max_radius;
	uint _pad0;
	uint _pad1;
} pc;

void main() {
	vec4 center = texture(sampler2D(u_textures[nonuniformEXT(pc.color_tex_id)], u_samplers[0]), in_uv);
	vec2 vel = texture(sampler2D(u_textures[nonuniformEXT(pc.velocity_tex_id)], u_samplers[1]), in_uv).rg * pc.intensity;

	float speed = length(vel);
	if (speed < 1e-5 || pc.sample_count <= 1u) {
		out_color = center;
		return;
	}

	if (speed > pc.max_radius) {
		vel *= pc.max_radius / speed;
	}

	float center_depth = texture(sampler2D(u_textures[nonuniformEXT(pc.depth_tex_id)], u_samplers[1]), in_uv).r;

	vec3 accum = center.rgb;
	float w_sum = 1.0;

	uint count = max(pc.sample_count, 2u);
	for (uint i = 0u; i < count; ++i) {
		float t = (float(i) / float(count - 1u)) - 0.5;
		vec2 sample_uv = clamp(in_uv + vel * t, vec2(0.001), vec2(0.999));

		float sample_depth = texture(sampler2D(u_textures[nonuniformEXT(pc.depth_tex_id)], u_samplers[1]), sample_uv).r;
		// Prevent far background from bleeding onto static foreground objects.
		float depth_w = smoothstep(center_depth - 0.002, center_depth - 0.0002, sample_depth);

		vec3 s = texture(sampler2D(u_textures[nonuniformEXT(pc.color_tex_id)], u_samplers[0]), sample_uv).rgb;
		accum += s * depth_w;
		w_sum += depth_w;
	}

	out_color = vec4(accum / w_sum, center.a);
}
