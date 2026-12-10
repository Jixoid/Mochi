// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın
#version 450

layout(location = 0) out vec2 out_uv;

void main() {
	vec2 uvs[3] = vec2[3](
		vec2(0.0, 0.0),
		vec2(0.0, 2.0),
		vec2(2.0, 0.0)
	);
	vec2 positions[3] = vec2[3](
		vec2(-1.0, -1.0),
		vec2(-1.0,  3.0),
		vec2( 3.0, -1.0)
	);
	out_uv = uvs[gl_VertexIndex];
	// On the far plane so the depth test rejects sky fragments behind geometry before shading.
	gl_Position = vec4(positions[gl_VertexIndex], 1.0, 1.0);
}
