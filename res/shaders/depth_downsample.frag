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
#extension GL_EXT_samplerless_texture_functions : require

layout(set = 0, binding = 0) uniform texture2D u_textures[];

layout(push_constant) uniform DepthDownsamplePushConstants {
	uint src_depth_tex_id;
} pc;

void main() {
	ivec2 size = textureSize(u_textures[nonuniformEXT(pc.src_depth_tex_id)], 0);
	ivec2 src = min(ivec2(gl_FragCoord.xy) * 2, size - 1);
	gl_FragDepth = texelFetch(u_textures[nonuniformEXT(pc.src_depth_tex_id)], src, 0).r;
}
