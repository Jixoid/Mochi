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


struct Vertex {
	vec4 position;
	vec4 normal;
	vec4 tangent;
	vec4 color;
	vec2 uv0;
	vec2 uv1;
	uvec4 joints;
	vec4 weights;
};

struct JointTransform {
	vec4 row0;
	vec4 row1;
	vec4 row2;
};

layout(buffer_reference, scalar) readonly buffer VertexBuffer {
	Vertex vertices[];
};

layout(buffer_reference, scalar) readonly buffer PositionBuffer {
	vec3 positions[];
};

layout(buffer_reference, scalar) readonly buffer JointBuffer {
	JointTransform joints[];
};

struct Instance {
	mat4 model;
	uvec2 joint_address;
	uvec2 _pad;
};

layout(buffer_reference, scalar, row_major) readonly buffer InstanceBuffer {
	Instance instances[];
};

layout(push_constant, scalar, row_major) uniform ShadowPushConstants {
	mat4 view_proj;
	uvec2 vertex_addr;
	uvec2 instance_addr;
	uvec2 position_addr;
} pc;

// Depth prepass and forward must produce bit-identical depth (forward tests against the prepass).
invariant gl_Position;

void main() {
	Instance inst = InstanceBuffer(pc.instance_addr).instances[gl_InstanceIndex];
	vec3 local_pos = PositionBuffer(pc.position_addr).positions[gl_VertexIndex];

	Vertex v;
	if ((inst.joint_address.x | inst.joint_address.y) != 0u) {
		v = VertexBuffer(pc.vertex_addr).vertices[gl_VertexIndex];
	}
	if ((inst.joint_address.x | inst.joint_address.y) != 0u && (v.weights.x + v.weights.y + v.weights.z + v.weights.w) > 0.001) {
		JointBuffer jbuf = JointBuffer(inst.joint_address);

		vec4 r0 = v.weights.x * jbuf.joints[v.joints.x].row0 +
		          v.weights.y * jbuf.joints[v.joints.y].row0 +
		          v.weights.z * jbuf.joints[v.joints.z].row0 +
		          v.weights.w * jbuf.joints[v.joints.w].row0;

		vec4 r1 = v.weights.x * jbuf.joints[v.joints.x].row1 +
		          v.weights.y * jbuf.joints[v.joints.y].row1 +
		          v.weights.z * jbuf.joints[v.joints.z].row1 +
		          v.weights.w * jbuf.joints[v.joints.w].row1;

		vec4 r2 = v.weights.x * jbuf.joints[v.joints.x].row2 +
		          v.weights.y * jbuf.joints[v.joints.y].row2 +
		          v.weights.z * jbuf.joints[v.joints.z].row2 +
		          v.weights.w * jbuf.joints[v.joints.w].row2;

		vec4 pos_h = vec4(local_pos, 1.0);
		local_pos = vec3(dot(r0, pos_h), dot(r1, pos_h), dot(r2, pos_h));
	}

	gl_Position = pc.view_proj * (inst.model * vec4(local_pos, 1.0));
}
