// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};


#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShaderKind {
	#[default]
	PostProcess,
	ObjectSurface,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShaderPinType {
	Float,
	Vec2,
	Vec3,
	Vec4,
}

impl ShaderPinType {
	pub fn qw_type(self) -> &'static str {
		match self {
			Self::Float => "f32",
			Self::Vec2 => "vec2",
			Self::Vec3 => "vec3",
			Self::Vec4 => "vec4",
		}
	}

	pub fn zero_expr(self) -> &'static str {
		match self {
			Self::Float => "0.0",
			Self::Vec2 => "vec2::splat(0.0)",
			Self::Vec3 => "vec3::splat(0.0)",
			Self::Vec4 => "vec4::splat(0.0)",
		}
	}

	pub fn one_expr(self) -> &'static str {
		match self {
			Self::Float => "1.0",
			Self::Vec2 => "vec2::splat(1.0)",
			Self::Vec3 => "vec3::splat(1.0)",
			Self::Vec4 => "vec4::splat(1.0)",
		}
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShaderPinDesc {
	pub name: &'static str,
	pub ty: ShaderPinType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShaderNodeCategory {
	Input,
	Op,
	Output,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum ShaderNodeKind {
	// Inputs
	ScreenColor,
	SceneDepth,
	Velocity,
	Uv,
	Resolution,
	Time,
	ConstFloat(f32),
	ConstVec3([f32; 3]),
	ConstVec4([f32; 4]),
	ParamFloat { index: u8 },

	// Ops
	Add,
	Sub,
	Mul,
	Div,
	Mix,
	Clamp,
	Sin,
	Cos,
	Abs,
	OneMinus,
	Length,
	Dot,
	Grayscale,
	SplitVec4,
	CombineVec4,
	SplitVec3,
	CombineVec3,
	SampleScreenOffset,

	// Object Surface Inputs & Output
	WorldPos,
	WorldNormal,
	ViewDir,
	VertexColor,
	Fresnel,
	BaseColor,
	MatEmissive,
	AlbedoTexture,
	SurfaceOutput,

	// Outputs
	PostProcessOutput,
}

const PIN_COLOR_OUT: [ShaderPinDesc; 1] = [ShaderPinDesc {
	name: "Color",
	ty: ShaderPinType::Vec4,
}];
const PIN_FLOAT_OUT: [ShaderPinDesc; 1] = [ShaderPinDesc {
	name: "Value",
	ty: ShaderPinType::Float,
}];
const PIN_VEC2_OUT: [ShaderPinDesc; 1] = [ShaderPinDesc {
	name: "Value",
	ty: ShaderPinType::Vec2,
}];
const PIN_VEC3_OUT: [ShaderPinDesc; 1] = [ShaderPinDesc {
	name: "Value",
	ty: ShaderPinType::Vec3,
}];
const PIN_VEC4_OUT: [ShaderPinDesc; 1] = [ShaderPinDesc {
	name: "Value",
	ty: ShaderPinType::Vec4,
}];

const PINS_AB_VEC4: [ShaderPinDesc; 2] = [
	ShaderPinDesc {
		name: "A",
		ty: ShaderPinType::Vec4,
	},
	ShaderPinDesc {
		name: "B",
		ty: ShaderPinType::Vec4,
	},
];
const PINS_MIX: [ShaderPinDesc; 3] = [
	ShaderPinDesc {
		name: "A",
		ty: ShaderPinType::Vec4,
	},
	ShaderPinDesc {
		name: "B",
		ty: ShaderPinType::Vec4,
	},
	ShaderPinDesc {
		name: "T",
		ty: ShaderPinType::Float,
	},
];
const PINS_CLAMP: [ShaderPinDesc; 3] = [
	ShaderPinDesc {
		name: "X",
		ty: ShaderPinType::Vec4,
	},
	ShaderPinDesc {
		name: "Min",
		ty: ShaderPinType::Float,
	},
	ShaderPinDesc {
		name: "Max",
		ty: ShaderPinType::Float,
	},
];
const PINS_SINGLE_VEC4: [ShaderPinDesc; 1] = [ShaderPinDesc {
	name: "X",
	ty: ShaderPinType::Vec4,
}];
const PINS_SINGLE_VEC3: [ShaderPinDesc; 1] = [ShaderPinDesc {
	name: "V",
	ty: ShaderPinType::Vec3,
}];
const PINS_AB_VEC3: [ShaderPinDesc; 2] = [
	ShaderPinDesc {
		name: "A",
		ty: ShaderPinType::Vec3,
	},
	ShaderPinDesc {
		name: "B",
		ty: ShaderPinType::Vec3,
	},
];
const PINS_SPLIT4_OUT: [ShaderPinDesc; 4] = [
	ShaderPinDesc {
		name: "R",
		ty: ShaderPinType::Float,
	},
	ShaderPinDesc {
		name: "G",
		ty: ShaderPinType::Float,
	},
	ShaderPinDesc {
		name: "B",
		ty: ShaderPinType::Float,
	},
	ShaderPinDesc {
		name: "A",
		ty: ShaderPinType::Float,
	},
];
const PINS_COMBINE4_IN: [ShaderPinDesc; 4] = [
	ShaderPinDesc {
		name: "R",
		ty: ShaderPinType::Float,
	},
	ShaderPinDesc {
		name: "G",
		ty: ShaderPinType::Float,
	},
	ShaderPinDesc {
		name: "B",
		ty: ShaderPinType::Float,
	},
	ShaderPinDesc {
		name: "A",
		ty: ShaderPinType::Float,
	},
];
const PINS_SPLIT3_OUT: [ShaderPinDesc; 3] = [
	ShaderPinDesc {
		name: "X",
		ty: ShaderPinType::Float,
	},
	ShaderPinDesc {
		name: "Y",
		ty: ShaderPinType::Float,
	},
	ShaderPinDesc {
		name: "Z",
		ty: ShaderPinType::Float,
	},
];
const PINS_COMBINE3_IN: [ShaderPinDesc; 3] = [
	ShaderPinDesc {
		name: "X",
		ty: ShaderPinType::Float,
	},
	ShaderPinDesc {
		name: "Y",
		ty: ShaderPinType::Float,
	},
	ShaderPinDesc {
		name: "Z",
		ty: ShaderPinType::Float,
	},
];
const PINS_OFFSET_IN: [ShaderPinDesc; 1] = [ShaderPinDesc {
	name: "OffsetUV",
	ty: ShaderPinType::Vec2,
}];
const PINS_PP_OUT_IN: [ShaderPinDesc; 1] = [ShaderPinDesc {
	name: "Color",
	ty: ShaderPinType::Vec4,
}];
const PINS_SURFACE_OUT_IN: [ShaderPinDesc; 3] = [
	ShaderPinDesc {
		name: "BaseColor",
		ty: ShaderPinType::Vec4,
	},
	ShaderPinDesc {
		name: "Emissive",
		ty: ShaderPinType::Vec3,
	},
	ShaderPinDesc {
		name: "Alpha",
		ty: ShaderPinType::Float,
	},
];

impl ShaderNodeKind {
	pub fn title(&self) -> String {
		match self {
			Self::ScreenColor => "Screen Color".to_string(),
			Self::SceneDepth => "Scene Depth".to_string(),
			Self::Velocity => "Velocity".to_string(),
			Self::Uv => "UV".to_string(),
			Self::Resolution => "Resolution".to_string(),
			Self::Time => "Time".to_string(),
			Self::ConstFloat(v) => format!("Float ({v:.2})"),
			Self::ConstVec3(v) => format!("Vec3 ({:.2}, {:.2}, {:.2})", v[0], v[1], v[2]),
			Self::ConstVec4(v) => format!("Vec4 ({:.2}, {:.2}, {:.2}, {:.2})", v[0], v[1], v[2], v[3]),
			Self::ParamFloat { index } => format!("Param {index}"),
			Self::Add => "Add".to_string(),
			Self::Sub => "Subtract".to_string(),
			Self::Mul => "Multiply".to_string(),
			Self::Div => "Divide".to_string(),
			Self::Mix => "Mix (Lerp)".to_string(),
			Self::Clamp => "Clamp 0..1".to_string(),
			Self::Sin => "Sin".to_string(),
			Self::Cos => "Cos".to_string(),
			Self::Abs => "Abs".to_string(),
			Self::OneMinus => "1 - X".to_string(),
			Self::Length => "Length".to_string(),
			Self::Dot => "Dot".to_string(),
			Self::Grayscale => "Grayscale".to_string(),
			Self::SplitVec4 => "Split Vec4".to_string(),
			Self::CombineVec4 => "Combine Vec4".to_string(),
			Self::SplitVec3 => "Split Vec3".to_string(),
			Self::CombineVec3 => "Combine Vec3".to_string(),
			Self::SampleScreenOffset => "Sample Screen Offset".to_string(),
			Self::WorldPos => "World Pos".to_string(),
			Self::WorldNormal => "World Normal".to_string(),
			Self::ViewDir => "View Dir".to_string(),
			Self::VertexColor => "Vertex Color".to_string(),
			Self::Fresnel => "Fresnel".to_string(),
			Self::BaseColor => "Material BaseColor".to_string(),
			Self::MatEmissive => "Material Emissive".to_string(),
			Self::AlbedoTexture => "Albedo Texture".to_string(),
			Self::SurfaceOutput => "Surface Output".to_string(),
			Self::PostProcessOutput => "PostProcess Output".to_string(),
		}
	}

	pub fn category(&self) -> ShaderNodeCategory {
		match self {
			Self::ScreenColor
			| Self::SceneDepth
			| Self::Velocity
			| Self::Uv
			| Self::Resolution
			| Self::Time
			| Self::ConstFloat(_)
			| Self::ConstVec3(_)
			| Self::ConstVec4(_)
			| Self::ParamFloat { .. }
			| Self::WorldPos
			| Self::WorldNormal
			| Self::ViewDir
			| Self::VertexColor
			| Self::Fresnel
			| Self::BaseColor
			| Self::MatEmissive
			| Self::AlbedoTexture => ShaderNodeCategory::Input,
			Self::PostProcessOutput | Self::SurfaceOutput => ShaderNodeCategory::Output,
			_ => ShaderNodeCategory::Op,
		}
	}

	pub fn inputs(&self) -> &'static [ShaderPinDesc] {
		match self {
			Self::ScreenColor
			| Self::SceneDepth
			| Self::Velocity
			| Self::Uv
			| Self::Resolution
			| Self::Time
			| Self::ConstFloat(_)
			| Self::ConstVec3(_)
			| Self::ConstVec4(_)
			| Self::ParamFloat { .. }
			| Self::WorldPos
			| Self::WorldNormal
			| Self::ViewDir
			| Self::VertexColor
			| Self::Fresnel
			| Self::BaseColor
			| Self::MatEmissive
			| Self::AlbedoTexture => &[],
			Self::Add | Self::Sub | Self::Mul | Self::Div => &PINS_AB_VEC4,
			Self::Mix => &PINS_MIX,
			Self::Clamp => &PINS_CLAMP,
			Self::Sin | Self::Cos | Self::Abs | Self::OneMinus | Self::Grayscale | Self::SplitVec4 => &PINS_SINGLE_VEC4,
			Self::Length | Self::SplitVec3 => &PINS_SINGLE_VEC3,
			Self::Dot => &PINS_AB_VEC3,
			Self::CombineVec4 => &PINS_COMBINE4_IN,
			Self::CombineVec3 => &PINS_COMBINE3_IN,
			Self::SampleScreenOffset => &PINS_OFFSET_IN,
			Self::SurfaceOutput => &PINS_SURFACE_OUT_IN,
			Self::PostProcessOutput => &PINS_PP_OUT_IN,
		}
	}

	pub fn outputs(&self) -> &'static [ShaderPinDesc] {
		match self {
			Self::ScreenColor
			| Self::SampleScreenOffset
			| Self::VertexColor
			| Self::BaseColor
			| Self::MatEmissive
			| Self::AlbedoTexture => &PIN_COLOR_OUT,
			Self::SceneDepth | Self::Time | Self::ConstFloat(_) | Self::ParamFloat { .. } | Self::Length | Self::Dot | Self::Fresnel => {
				&PIN_FLOAT_OUT
			}
			Self::Velocity | Self::Uv | Self::Resolution => &PIN_VEC2_OUT,
			Self::ConstVec3(_) | Self::Grayscale | Self::CombineVec3 | Self::WorldPos | Self::WorldNormal | Self::ViewDir => &PIN_VEC3_OUT,
			Self::ConstVec4(_)
			| Self::Add
			| Self::Sub
			| Self::Mul
			| Self::Div
			| Self::Mix
			| Self::Clamp
			| Self::Sin
			| Self::Cos
			| Self::Abs
			| Self::OneMinus
			| Self::CombineVec4 => &PIN_VEC4_OUT,
			Self::SplitVec4 => &PINS_SPLIT4_OUT,
			Self::SplitVec3 => &PINS_SPLIT3_OUT,
			Self::PostProcessOutput | Self::SurfaceOutput => &[],
		}
	}
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ShaderGraphNode {
	pub id: u32,
	pub kind: ShaderNodeKind,
	pub position: [f32; 2],
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ShaderGraphLink {
	pub from_node: u32,
	pub from_pin: usize,
	pub to_node: u32,
	pub to_pin: usize,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ShaderGraph {
	pub name: String,
	#[serde(default)]
	pub kind: ShaderKind,
	pub nodes: Vec<ShaderGraphNode>,
	pub links: Vec<ShaderGraphLink>,
}

impl ShaderGraph {
	pub fn default_post_process(name: impl Into<String>) -> Self {
		Self {
			name: name.into(),
			kind: ShaderKind::PostProcess,
			nodes: vec![
				ShaderGraphNode {
					id: 1,
					kind: ShaderNodeKind::ScreenColor,
					position: [60.0, 140.0],
				},
				ShaderGraphNode {
					id: 2,
					kind: ShaderNodeKind::PostProcessOutput,
					position: [420.0, 140.0],
				},
			],
			links: vec![ShaderGraphLink {
				from_node: 1,
				from_pin: 0,
				to_node: 2,
				to_pin: 0,
			}],
		}
	}

	pub fn default_object_surface(name: impl Into<String>) -> Self {
		Self {
			name: name.into(),
			kind: ShaderKind::ObjectSurface,
			nodes: vec![
				ShaderGraphNode {
					id: 1,
					kind: ShaderNodeKind::BaseColor,
					position: [60.0, 140.0],
				},
				ShaderGraphNode {
					id: 2,
					kind: ShaderNodeKind::SurfaceOutput,
					position: [420.0, 140.0],
				},
			],
			links: vec![ShaderGraphLink {
				from_node: 1,
				from_pin: 0,
				to_node: 2,
				to_pin: 0,
			}],
		}
	}

	pub fn generate_qw(&self) -> Result<String, String> {
		let output_node = self
			.nodes
			.iter()
			.find(|n| match self.kind {
				ShaderKind::PostProcess => matches!(n.kind, ShaderNodeKind::PostProcessOutput),
				ShaderKind::ObjectSurface => matches!(n.kind, ShaderNodeKind::SurfaceOutput),
			})
			.ok_or_else(|| match self.kind {
				ShaderKind::PostProcess => "ShaderGraph is missing a PostProcessOutput node".to_string(),
				ShaderKind::ObjectSurface => "ShaderGraph is missing a SurfaceOutput node".to_string(),
			})?;

		let node_map: HashMap<u32, &ShaderGraphNode> = self.nodes.iter().map(|n| (n.id, n)).collect();
		let mut incoming: HashMap<(u32, usize), &ShaderGraphLink> = HashMap::new();
		for link in &self.links {
			incoming.insert((link.to_node, link.to_pin), link);
		}

		let mut order: Vec<u32> = Vec::new();
		let mut visiting: HashSet<u32> = HashSet::new();
		let mut visited: HashSet<u32> = HashSet::new();

		fn topo_dfs(
			id: u32,
			node_map: &HashMap<u32, &ShaderGraphNode>,
			incoming: &HashMap<(u32, usize), &ShaderGraphLink>,
			visiting: &mut HashSet<u32>,
			visited: &mut HashSet<u32>,
			order: &mut Vec<u32>,
		) -> Result<(), String> {
			if visited.contains(&id) {
				return Ok(());
			}
			if !visiting.insert(id) {
				return Err("ShaderGraph contains a cycle".to_string());
			}
			let node = node_map.get(&id).ok_or_else(|| format!("Missing node id {id}"))?;
			for pin_idx in 0..node.kind.inputs().len() {
				if let Some(link) = incoming.get(&(id, pin_idx)) {
					topo_dfs(link.from_node, node_map, incoming, visiting, visited, order)?;
				}
			}
			visiting.remove(&id);
			visited.insert(id);
			order.push(id);
			Ok(())
		}

		topo_dfs(output_node.id, &node_map, &incoming, &mut visiting, &mut visited, &mut order)?;

		let mut out = String::new();
		match self.kind {
			ShaderKind::PostProcess => {
				out.push_str(
					"// Auto-generated by Mochi Shader Builder (PurplePrint)\n\
					use core::gpu::*;\n\n\
					![layout: scalar]\n\
					struct Params {\n\
					\tpub v: [f32; 16];\n\
					}\n\n\
					![layout: scalar]\n\
					struct Push {\n\
					\tpub scene_addr: u64;\n\
					\tpub params: BufPtr<Params>;\n\
					\tpub exposure_addr: u64;\n\
					\tpub inputs: [u32; 8];\n\
					\tpub width: u32;\n\
					\tpub height: u32;\n\
					\tpub src_width: u32;\n\
					\tpub src_height: u32;\n\
					\tpub time: f32;\n\
					\tpub delta_time: f32;\n\
					\tpub frame: u32;\n\
					\tpub valid: u32;\n\
					\tpub mip: u32;\n\
					\tpub exposure: f32;\n\
					\tpub auto_exposure: u32;\n\
					\tpub _pad: u32;\n\
					}\n\n\
					![fragment]\n\
					pub fun main(\n\
					\t![loc = 0] uv: vec2,\n\
					\t![push_constant] pc: Push,\n\
					\t![group = 0, binding = 0] u_textures: &[Texture2D],\n\
					\t![group = 0, binding = 2] u_samplers: &[Sampler],\n\
					) -> ![loc = 0] vec4 {\n\
					\tlet params = pc.params;\n",
				);
			}
			ShaderKind::ObjectSurface => {
				out.push_str(
					"// Auto-generated Object Surface shader by Mochi Shader Builder (PurplePrint)\n\
					use core::gpu::*;\n\n\
					![layout: scalar]\n\
					struct DirectionalLight {\n\
					\tpub direction: vec4;\n\
					\tpub color: vec4;\n\
					}\n\n\
					![layout: scalar, matrix: row_major]\n\
					struct SceneFrameData {\n\
					\tpub view: mat4;\n\
					\tpub proj: mat4;\n\
					\tpub view_proj: mat4;\n\
					\tpub inv_view_proj: mat4;\n\
					\tpub camera_position: vec4;\n\
					\tpub ambient_color: vec4;\n\
					\tpub _addrs: [u64; 5];\n\
					\tpub cluster_screen_size: vec2;\n\
					\tpub z_near: f32;\n\
					\tpub z_far: f32;\n\
					\tpub cluster_dims: uvec4;\n\
					\tpub dir_light_count: u32;\n\
					\tpub point_light_count: u32;\n\
					\tpub spot_light_count: u32;\n\
					\tpub mip_bias: f32;\n\
					\tpub _pad1_0: u32;\n\
					\tpub _pad1_1: u32;\n\
					\tpub dir_lights: [DirectionalLight; 4];\n\
					}\n\n\
					![layout: scalar]\n\
					struct PbrMaterialData {\n\
					\tpub base_color: vec4;\n\
					\tpub emissive: vec4;\n\
					\tpub roughness: f32;\n\
					\tpub metallic: f32;\n\
					\tpub normal_scale: f32;\n\
					\tpub occlusion: f32;\n\
					\tpub alpha_cutoff: f32;\n\
					\tpub albedo_texture_id: u32;\n\
					\tpub normal_texture_id: u32;\n\
					\tpub orm_texture_id: u32;\n\
					\tpub emissive_texture_id: u32;\n\
					\tpub _pad0: u32;\n\
					\tpub _pad1: u32;\n\
					\tpub _pad2: u32;\n\
					}\n\n\
					![layout: scalar]\n\
					struct PushConstants {\n\
					\tpub scene_address: BufPtr<SceneFrameData>;\n\
					\tpub vertex_address: u64;\n\
					\tpub material_address: BufPtr<[PbrMaterialData]>;\n\
					\tpub instance_address: u64;\n\
					\tpub material_id: u32;\n\
					\tpub _flags: u32;\n\
					}\n\n\
					![fragment]\n\
					pub fun main(\n\
					\t![loc = 0] in_world_pos: vec3,\n\
					\t![loc = 1] in_normal: vec3,\n\
					\t![loc = 2] in_color: vec4,\n\
					\t![loc = 3] in_uv: vec2,\n\
					\t![loc = 4] in_tangent: vec4,\n\
					\t![push_constant] pc: PushConstants,\n\
					\t![group = 0, binding = 0] u_textures: &[Texture2D],\n\
					\t![group = 0, binding = 2] u_samplers: &[Sampler],\n\
					) -> ![loc = 0] vec4 {\n\
					\tlet scene_ptr = pc.scene_address;\n\
					\tlet scene = scene_ptr.^;\n\
					\tlet mat_buf = pc.material_address;\n\
					\tlet mat = mat_buf[pc.material_id as usize];\n\
					\tlet uv = in_uv;\n\
					\tlet surf_n = in_normal.normalize();\n\
					\tlet view_dir = (scene.camera_position.:xyz - in_world_pos).normalize();\n",
				);
			}
		}

		let mut pin_exprs: HashMap<(u32, usize), (String, ShaderPinType)> = HashMap::new();

		let resolve_input = |pin_exprs: &HashMap<(u32, usize), (String, ShaderPinType)>,
		                     node_id: u32,
		                     pin_idx: usize,
		                     target_ty: ShaderPinType,
		                     default_expr: &str|
		 -> String {
			if let Some(link) = incoming.get(&(node_id, pin_idx))
				&& let Some((src_expr, src_ty)) = pin_exprs.get(&(link.from_node, link.from_pin))
			{
				return coerce_expr(src_expr, *src_ty, target_ty);
			}
			default_expr.to_string()
		};

		for &id in &order {
			let node = node_map[&id];
			let var = format!("n_{id}");
			match &node.kind {
				ShaderNodeKind::ScreenColor => {
					let _ = writeln!(out, "\tlet {var} = u_textures[pc.inputs[0].nonuniform() as usize].sample(u_samplers[0], uv);");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec4));
				}
				ShaderNodeKind::SceneDepth => {
					let _ = writeln!(out, "\tlet {var} = u_textures[pc.inputs[1].nonuniform() as usize].sample(u_samplers[1], uv).x;");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Float));
				}
				ShaderNodeKind::Velocity => {
					let _ = writeln!(out, "\tlet {var} = u_textures[pc.inputs[2].nonuniform() as usize].sample(u_samplers[1], uv).:xy;");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec2));
				}
				ShaderNodeKind::Uv => {
					let _ = writeln!(out, "\tlet {var} = uv;");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec2));
				}
				ShaderNodeKind::Resolution => {
					let _ = writeln!(out, "\tlet {var} = vec2::new(pc.width as f32, pc.height as f32);");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec2));
				}
				ShaderNodeKind::Time => {
					let _ = writeln!(out, "\tlet {var} = pc.time;");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Float));
				}
				ShaderNodeKind::ConstFloat(v) => {
					let _ = writeln!(out, "\tlet {var}: f32 = {v:?};");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Float));
				}
				ShaderNodeKind::ConstVec3(v) => {
					let _ = writeln!(out, "\tlet {var} = vec3::new({:?}, {:?}, {:?});", v[0], v[1], v[2]);
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec3));
				}
				ShaderNodeKind::ConstVec4(v) => {
					let _ = writeln!(out, "\tlet {var} = vec4::new({:?}, {:?}, {:?}, {:?});", v[0], v[1], v[2], v[3]);
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec4));
				}
				ShaderNodeKind::ParamFloat { index } => {
					let idx = (*index as usize).min(15);
					let _ = writeln!(out, "\tlet {var}: f32 = params.^.v[{idx}];");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Float));
				}
				ShaderNodeKind::Add => {
					let a = resolve_input(&pin_exprs, id, 0, ShaderPinType::Vec4, ShaderPinType::Vec4.zero_expr());
					let b = resolve_input(&pin_exprs, id, 1, ShaderPinType::Vec4, ShaderPinType::Vec4.zero_expr());
					let _ = writeln!(out, "\tlet {var} = {a} + {b};");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec4));
				}
				ShaderNodeKind::Sub => {
					let a = resolve_input(&pin_exprs, id, 0, ShaderPinType::Vec4, ShaderPinType::Vec4.zero_expr());
					let b = resolve_input(&pin_exprs, id, 1, ShaderPinType::Vec4, ShaderPinType::Vec4.zero_expr());
					let _ = writeln!(out, "\tlet {var} = {a} - {b};");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec4));
				}
				ShaderNodeKind::Mul => {
					let a = resolve_input(&pin_exprs, id, 0, ShaderPinType::Vec4, ShaderPinType::Vec4.one_expr());
					let b = resolve_input(&pin_exprs, id, 1, ShaderPinType::Vec4, ShaderPinType::Vec4.one_expr());
					let _ = writeln!(out, "\tlet {var} = {a} * {b};");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec4));
				}
				ShaderNodeKind::Div => {
					let a = resolve_input(&pin_exprs, id, 0, ShaderPinType::Vec4, ShaderPinType::Vec4.zero_expr());
					let b = resolve_input(&pin_exprs, id, 1, ShaderPinType::Vec4, ShaderPinType::Vec4.one_expr());
					let _ = writeln!(out, "\tlet {var} = {a} / {b};");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec4));
				}
				ShaderNodeKind::Mix => {
					let a = resolve_input(&pin_exprs, id, 0, ShaderPinType::Vec4, ShaderPinType::Vec4.zero_expr());
					let b = resolve_input(&pin_exprs, id, 1, ShaderPinType::Vec4, ShaderPinType::Vec4.one_expr());
					let t = resolve_input(&pin_exprs, id, 2, ShaderPinType::Float, "0.5");
					let _ = writeln!(out, "\tlet {var} = {a} + ({b} - {a}) * {t};");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec4));
				}
				ShaderNodeKind::Clamp => {
					let x = resolve_input(&pin_exprs, id, 0, ShaderPinType::Vec4, ShaderPinType::Vec4.zero_expr());
					let lo = resolve_input(&pin_exprs, id, 1, ShaderPinType::Float, "0.0");
					let hi = resolve_input(&pin_exprs, id, 2, ShaderPinType::Float, "1.0");
					let _ = writeln!(
						out,
						"\tlet {var}_x = {x}; let {var} = vec4::new({var}_x.x.clamp({lo}, {hi}), {var}_x.y.clamp({lo}, {hi}), {var}_x.z.clamp({lo}, {hi}), {var}_x.w.clamp({lo}, {hi}));"
					);
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec4));
				}
				ShaderNodeKind::Sin => {
					let x = resolve_input(&pin_exprs, id, 0, ShaderPinType::Vec4, ShaderPinType::Vec4.zero_expr());
					let _ = writeln!(out, "\tlet {var} = {x}.sin();");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec4));
				}
				ShaderNodeKind::Cos => {
					let x = resolve_input(&pin_exprs, id, 0, ShaderPinType::Vec4, ShaderPinType::Vec4.zero_expr());
					let _ = writeln!(out, "\tlet {var} = {x}.cos();");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec4));
				}
				ShaderNodeKind::Abs => {
					let x = resolve_input(&pin_exprs, id, 0, ShaderPinType::Vec4, ShaderPinType::Vec4.zero_expr());
					let _ = writeln!(out, "\tlet {var} = {x}.abs();");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec4));
				}
				ShaderNodeKind::OneMinus => {
					let x = resolve_input(&pin_exprs, id, 0, ShaderPinType::Vec4, ShaderPinType::Vec4.zero_expr());
					let _ = writeln!(out, "\tlet {var} = vec4::splat(1.0) - {x};");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec4));
				}
				ShaderNodeKind::Length => {
					let v = resolve_input(&pin_exprs, id, 0, ShaderPinType::Vec3, ShaderPinType::Vec3.zero_expr());
					let _ = writeln!(out, "\tlet {var} = {v}.length();");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Float));
				}
				ShaderNodeKind::Dot => {
					let a = resolve_input(&pin_exprs, id, 0, ShaderPinType::Vec3, ShaderPinType::Vec3.zero_expr());
					let b = resolve_input(&pin_exprs, id, 1, ShaderPinType::Vec3, ShaderPinType::Vec3.zero_expr());
					let _ = writeln!(out, "\tlet {var} = {a}.dot({b});");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Float));
				}
				ShaderNodeKind::Grayscale => {
					let c = resolve_input(&pin_exprs, id, 0, ShaderPinType::Vec4, ShaderPinType::Vec4.zero_expr());
					let _ = writeln!(
						out,
						"\tlet {var}_c = {c}; let {var}_l = {var}_c.x * 0.2126 + {var}_c.y * 0.7152 + {var}_c.z * 0.0722; let {var} = vec3::splat({var}_l);"
					);
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec3));
				}
				ShaderNodeKind::SplitVec4 => {
					let v = resolve_input(&pin_exprs, id, 0, ShaderPinType::Vec4, ShaderPinType::Vec4.zero_expr());
					let _ = writeln!(out, "\tlet {var} = {v};");
					pin_exprs.insert((id, 0), (format!("{var}.x"), ShaderPinType::Float));
					pin_exprs.insert((id, 1), (format!("{var}.y"), ShaderPinType::Float));
					pin_exprs.insert((id, 2), (format!("{var}.z"), ShaderPinType::Float));
					pin_exprs.insert((id, 3), (format!("{var}.w"), ShaderPinType::Float));
				}
				ShaderNodeKind::CombineVec4 => {
					let r = resolve_input(&pin_exprs, id, 0, ShaderPinType::Float, "0.0");
					let g = resolve_input(&pin_exprs, id, 1, ShaderPinType::Float, "0.0");
					let b = resolve_input(&pin_exprs, id, 2, ShaderPinType::Float, "0.0");
					let a = resolve_input(&pin_exprs, id, 3, ShaderPinType::Float, "1.0");
					let _ = writeln!(out, "\tlet {var} = vec4::new({r}, {g}, {b}, {a});");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec4));
				}
				ShaderNodeKind::SplitVec3 => {
					let v = resolve_input(&pin_exprs, id, 0, ShaderPinType::Vec3, ShaderPinType::Vec3.zero_expr());
					let _ = writeln!(out, "\tlet {var} = {v};");
					pin_exprs.insert((id, 0), (format!("{var}.x"), ShaderPinType::Float));
					pin_exprs.insert((id, 1), (format!("{var}.y"), ShaderPinType::Float));
					pin_exprs.insert((id, 2), (format!("{var}.z"), ShaderPinType::Float));
				}
				ShaderNodeKind::CombineVec3 => {
					let x = resolve_input(&pin_exprs, id, 0, ShaderPinType::Float, "0.0");
					let y = resolve_input(&pin_exprs, id, 1, ShaderPinType::Float, "0.0");
					let z = resolve_input(&pin_exprs, id, 2, ShaderPinType::Float, "0.0");
					let _ = writeln!(out, "\tlet {var} = vec3::new({x}, {y}, {z});");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec3));
				}
				ShaderNodeKind::SampleScreenOffset => {
					let off = resolve_input(&pin_exprs, id, 0, ShaderPinType::Vec2, ShaderPinType::Vec2.zero_expr());
					let _ = writeln!(
						out,
						"\tlet {var} = u_textures[pc.inputs[0].nonuniform() as usize].sample(u_samplers[0], uv + {off});"
					);
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec4));
				}
				ShaderNodeKind::WorldPos => {
					let _ = writeln!(out, "\tlet {var} = in_world_pos;");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec3));
				}
				ShaderNodeKind::WorldNormal => {
					let _ = writeln!(out, "\tlet {var} = surf_n;");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec3));
				}
				ShaderNodeKind::ViewDir => {
					let _ = writeln!(out, "\tlet {var} = view_dir;");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec3));
				}
				ShaderNodeKind::VertexColor => {
					let _ = writeln!(out, "\tlet {var} = in_color;");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec4));
				}
				ShaderNodeKind::Fresnel => {
					let _ = writeln!(
						out,
						"\tlet {var}_ndv = (1.0 - surf_n.dot(view_dir).max(0.0)).clamp(0.0, 1.0); let {var}_2 = {var}_ndv * {var}_ndv; let {var} = {var}_2 * {var}_2 * {var}_ndv;"
					);
					pin_exprs.insert((id, 0), (var, ShaderPinType::Float));
				}
				ShaderNodeKind::BaseColor => {
					let _ = writeln!(out, "\tlet {var} = mat.base_color;");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec4));
				}
				ShaderNodeKind::MatEmissive => {
					let _ = writeln!(out, "\tlet {var} = mat.emissive;");
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec4));
				}
				ShaderNodeKind::AlbedoTexture => {
					let _ = writeln!(
						out,
						"\tvar {var} = vec4::splat(1.0);\n\
						\tif mat.albedo_texture_id != 0xFFFFFFFF {{ {var} = u_textures[mat.albedo_texture_id.nonuniform() as usize].sample(u_samplers[2], uv); }}"
					);
					pin_exprs.insert((id, 0), (var, ShaderPinType::Vec4));
				}
				ShaderNodeKind::SurfaceOutput => {
					let base = resolve_input(&pin_exprs, id, 0, ShaderPinType::Vec4, "mat.base_color");
					let emissive = resolve_input(&pin_exprs, id, 1, ShaderPinType::Vec3, "vec3::splat(0.0)");
					let alpha = resolve_input(&pin_exprs, id, 2, ShaderPinType::Float, "1.0");
					let _ = writeln!(
						out,
						"\tlet out_base = {base};\n\
						\tlet out_em = {emissive};\n\
						\tlet out_a = {alpha};\n\
						\tvar lit = vec3::new(out_base.x * scene.ambient_color.x, out_base.y * scene.ambient_color.y, out_base.z * scene.ambient_color.z);\n\
						\tlet dir_count = scene.dir_light_count.min(4);\n\
						\tvar di: u32 = 0;\n\
						\twhile di < dir_count {{\n\
						\t\tlet dl = scene.dir_lights[di as usize];\n\
						\t\tlet l = (dl.direction.:xyz * -1.0).normalize();\n\
						\t\tlet ndl = surf_n.dot(l).max(0.0);\n\
						\t\tlet rad = dl.color.:xyz * (dl.color.w * ndl);\n\
						\t\tlit = lit + vec3::new(out_base.x * rad.x, out_base.y * rad.y, out_base.z * rad.z);\n\
						\t\tdi = di + 1;\n\
						\t}}\n\
						\tlet final_rgb = lit + out_em;\n\
						\tvec4::new(final_rgb.x, final_rgb.y, final_rgb.z, (out_base.w * out_a).clamp(0.0, 1.0))"
					);
				}
				ShaderNodeKind::PostProcessOutput => {
					let col = resolve_input(
						&pin_exprs,
						id,
						0,
						ShaderPinType::Vec4,
						"u_textures[pc.inputs[0].nonuniform() as usize].sample(u_samplers[0], uv)",
					);
					let _ = writeln!(out, "\t{col}");
				}
			}
		}

		out.push_str("}\n");
		Ok(out)
	}
}

fn coerce_expr(expr: &str, from: ShaderPinType, to: ShaderPinType) -> String {
	if from == to {
		return expr.to_string();
	}
	match (from, to) {
		(ShaderPinType::Float, ShaderPinType::Vec2) => format!("vec2::splat({expr})"),
		(ShaderPinType::Float, ShaderPinType::Vec3) => format!("vec3::splat({expr})"),
		(ShaderPinType::Float, ShaderPinType::Vec4) => format!("vec4::splat({expr})"),
		(ShaderPinType::Vec2, ShaderPinType::Float) => format!("({expr}).x"),
		(ShaderPinType::Vec2, ShaderPinType::Vec3) => format!("vec3::new(({expr}).x, ({expr}).y, 0.0)"),
		(ShaderPinType::Vec2, ShaderPinType::Vec4) => format!("vec4::new(({expr}).x, ({expr}).y, 0.0, 1.0)"),
		(ShaderPinType::Vec3, ShaderPinType::Float) => format!("({expr}).x"),
		(ShaderPinType::Vec3, ShaderPinType::Vec2) => format!("({expr}).:xy"),
		(ShaderPinType::Vec3, ShaderPinType::Vec4) => format!("vec4::new(({expr}).x, ({expr}).y, ({expr}).z, 1.0)"),
		(ShaderPinType::Vec4, ShaderPinType::Float) => format!("({expr}).x"),
		(ShaderPinType::Vec4, ShaderPinType::Vec2) => format!("({expr}).:xy"),
		(ShaderPinType::Vec4, ShaderPinType::Vec3) => format!("({expr}).:xyz"),
		_ => expr.to_string(),
	}
}
