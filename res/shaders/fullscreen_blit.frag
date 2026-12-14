#version 450
#extension GL_EXT_nonuniform_qualifier : enable

layout(location = 0) in vec2 in_uv;
layout(location = 0) out vec4 out_color;

layout(set = 0, binding = 0) uniform texture2D u_textures[];
layout(set = 0, binding = 2) uniform sampler u_samplers[];

layout(push_constant) uniform FullscreenBlitPushConstants {
	uint texture_id;
	uint _pad0;
	uint _pad1;
	uint _pad2;
} pc;

void main() {
	out_color = texture(sampler2D(u_textures[nonuniformEXT(pc.texture_id)], u_samplers[0]), in_uv);
}
