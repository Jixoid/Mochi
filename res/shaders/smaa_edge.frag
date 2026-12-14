#version 450
#extension GL_EXT_nonuniform_qualifier : enable

layout(location = 0) in vec2 in_uv;
layout(location = 1) in vec4 in_offsets[3];
layout(location = 0) out vec2 out_edges;

layout(set = 0, binding = 0) uniform texture2D u_textures[];
layout(set = 0, binding = 2) uniform sampler u_samplers[];

layout(push_constant) uniform SmaaEdgePushConstants {
	vec4 rt_metrics;
	uint color_tex_id;
	uint _pad0;
	uint _pad1;
	uint _pad2;
} pc;

#define SMAA_GLSL_4 1
#define SMAA_PRESET_HIGH 1
#define SMAA_INCLUDE_VS 0
#define SMAA_INCLUDE_PS 1
#define SMAA_RT_METRICS pc.rt_metrics
#define MOCHI_SPLIT_SAMPLERS 1
#include "SMAA.h"

void main() {
	out_edges = SMAAColorEdgeDetectionPS(in_uv, in_offsets, u_textures[nonuniformEXT(pc.color_tex_id)]);
}
