// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın



use serde::{Deserialize, Serialize};

use crate::MPOST_MAGIC;
use crate::asset_path::{AssetKind, cooked_path, source_path};
use crate::container::{AssetFileError, Blob, Loaded};


const FORMAT_VERSION: u16 = 1;

/// Most textures one pass reads.
pub const MAX_PASS_INPUTS: usize = 8;

/// Names every effect can read: the image at its stage, scene depth and screen-space motion.
pub const INPUT_COLOR: &str = "color";
pub const INPUT_DEPTH: &str = "depth";
pub const INPUT_VELOCITY: &str = "velocity";

/// Where a post effect runs in the frame.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PostStage {
	/// HDR scene color at render resolution, before temporal AA and upscaling.
	Scene,
	/// HDR color at display resolution, before tonemapping.
	Hdr,
	/// The tonemapped image, before anti-aliasing.
	Ldr,
}

/// A parameter's type and default value.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum ParamValue {
	Float(f32),
	Vec2([f32; 2]),
	Vec3([f32; 3]),
	Vec4([f32; 4]),
	/// Linear RGBA.
	Color([f32; 4]),
	Int(i32),
	Bool(bool),
}

impl ParamValue {
	/// Size in the parameter buffer (scalar layout: tightly packed in declaration order).
	pub fn size(self) -> usize {
		match self {
			Self::Float(_) | Self::Int(_) | Self::Bool(_) => 4,
			Self::Vec2(_) => 8,
			Self::Vec3(_) => 12,
			Self::Vec4(_) | Self::Color(_) => 16,
		}
	}

	/// The value as up to four floats (ints and bools as their numeric value).
	pub fn to_array(self) -> [f32; 4] {
		match self {
			Self::Float(x) => [x, 0.0, 0.0, 0.0],
			Self::Vec2([x, y]) => [x, y, 0.0, 0.0],
			Self::Vec3([x, y, z]) => [x, y, z, 0.0],
			Self::Vec4(v) | Self::Color(v) => v,
			Self::Int(i) => [i as f32, 0.0, 0.0, 0.0],
			Self::Bool(b) => [b as i32 as f32, 0.0, 0.0, 0.0],
		}
	}

	/// The same type with the value taken from `v` (see [`ParamValue::to_array`]).
	pub fn with_array(self, v: [f32; 4]) -> Self {
		match self {
			Self::Float(_) => Self::Float(v[0]),
			Self::Vec2(_) => Self::Vec2([v[0], v[1]]),
			Self::Vec3(_) => Self::Vec3([v[0], v[1], v[2]]),
			Self::Vec4(_) => Self::Vec4(v),
			Self::Color(_) => Self::Color(v),
			Self::Int(_) => Self::Int(v[0].round() as i32),
			Self::Bool(_) => Self::Bool(v[0] != 0.0),
		}
	}

	/// Appends the value's bytes as the shader reads them.
	pub fn write(self, out: &mut Vec<u8>) {
		match self {
			Self::Int(i) => out.extend_from_slice(&i.to_le_bytes()),
			Self::Bool(b) => out.extend_from_slice(&(b as u32).to_le_bytes()),
			_ => {
				let v = self.to_array();
				for x in &v[..self.size() / 4] {
					out.extend_from_slice(&x.to_le_bytes());
				}
			}
		}
	}
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PostParam {
	pub name: String,
	/// Type and default value.
	pub value: ParamValue,
	/// Slider range in the editor.
	#[serde(default)]
	pub range: Option<(f32, f32)>,
}

/// Format of an effect texture.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextureFormat {
	/// The stage's color format: 16-bit float RGBA at `Scene`/`Hdr`, the output format at `Ldr`.
	#[default]
	Stage,
	Rgba16F,
	Rgba8,
	Rg16F,
	R16F,
	R32F,
}

/// A texture the effect's passes write and read.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct PostTexture {
	pub name: String,
	/// Size relative to the stage's image.
	pub scale: f32,
	pub format: TextureFormat,
	/// Kept across frames: a pass that reads it before any pass of this frame wrote it gets last frame's.
	pub history: bool,
}

impl Default for PostTexture {
	fn default() -> Self {
		Self { name: String::new(), scale: 1.0, format: TextureFormat::Stage, history: false }
	}
}

/// A fullscreen fragment pass.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PostPass {
	/// Fragment shader (`.frag.qw` or a post-process `.mshader.ron`).
	pub shader: String,
	/// Textures the shader samples, in the order of its `inputs` push constant.
	#[serde(default)]
	pub inputs: Vec<String>,
	/// The texture it writes; writing `color` makes the result the image later effects see.
	#[serde(default = "default_output")]
	pub output: String,
}

fn default_output() -> String {
	INPUT_COLOR.to_string()
}

/// A post effect (`.mpost.ron`): passes run in order at `stage`. The source names project files; the cooked
/// `.mpost` names their cooked files.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PostEffect {
	pub stage: PostStage,
	#[serde(default)]
	pub params: Vec<PostParam>,
	#[serde(default)]
	pub textures: Vec<PostTexture>,
	pub passes: Vec<PostPass>,
}

impl PostEffect {
	pub fn param(&self, name: &str) -> Option<&PostParam> {
		self.params.iter().find(|p| p.name == name)
	}

	pub fn texture(&self, name: &str) -> Option<&PostTexture> {
		self.textures.iter().find(|t| t.name == name)
	}

	/// Whether a pass samples `name` (`velocity` decides whether the frame renders motion vectors).
	pub fn reads(&self, name: &str) -> bool {
		self.passes.iter().any(|p| p.inputs.iter().any(|i| i == name))
	}

	/// The shaders of the passes.
	pub fn files(&self) -> Vec<&str> {
		self.passes.iter().map(|p| p.shader.as_str()).filter(|s| !s.is_empty()).collect()
	}

	/// Checks names, inputs and outputs.
	pub fn validate(&self) -> Result<(), String> {
		let builtin = [INPUT_COLOR, INPUT_DEPTH, INPUT_VELOCITY];
		for (i, p) in self.params.iter().enumerate() {
			if p.name.is_empty() || self.params[..i].iter().any(|q| q.name == p.name) {
				return Err(format!("parameter '{}' is unnamed or declared twice", p.name));
			}
		}
		for (i, t) in self.textures.iter().enumerate() {
			if t.name.is_empty() || builtin.contains(&t.name.as_str()) || self.textures[..i].iter().any(|u| u.name == t.name) {
				return Err(format!("texture '{}' is unnamed, reserved or declared twice", t.name));
			}
			if !(t.scale > 0.0 && t.scale <= 4.0) {
				return Err(format!("texture '{}': scale must be in (0, 4]", t.name));
			}
		}
		if self.passes.is_empty() {
			return Err("an effect needs at least one pass".to_string());
		}
		let mut written: Vec<&str> = Vec::new();
		for (i, pass) in self.passes.iter().enumerate() {
			let who = format!("pass {i} ('{}')", pass.shader);
			// Cooked effects name `.mshader` files.
			if AssetKind::of(&pass.shader) != Some(AssetKind::Shader) && !pass.shader.ends_with(".mshader") {
				return Err(format!("{who}: not a shader file"));
			}
			if pass.inputs.len() > MAX_PASS_INPUTS {
				return Err(format!("{who}: reads more than {MAX_PASS_INPUTS} textures"));
			}
			for input in &pass.inputs {
				let texture = self.texture(input);
				let known = builtin.contains(&input.as_str()) || texture.is_some();
				if !known {
					return Err(format!("{who}: reads unknown texture '{input}'"));
				}
				if texture.is_some_and(|t| !t.history) && !written.contains(&input.as_str()) {
					return Err(format!("{who}: reads '{input}' before a pass writes it"));
				}
				if *input == pass.output && texture.is_some_and(|t| !t.history) {
					return Err(format!("{who}: reads and writes '{input}'"));
				}
			}
			match self.texture(&pass.output) {
				_ if pass.output == INPUT_COLOR => {}
				None => return Err(format!("{who}: writes unknown texture '{}'", pass.output)),
				Some(t) if t.history && written.contains(&t.name.as_str()) => {
					return Err(format!("{who}: history texture '{}' is written twice", t.name));
				}
				Some(_) => {}
			}
			written.push(&pass.output);
		}
		if !written.contains(&INPUT_COLOR) {
			return Err("no pass writes 'color'".to_string());
		}
		Ok(())
	}

	/// The effect with its shader references replaced by their cooked paths.
	pub fn cooked(&self) -> Self {
		self.map_shaders(cooked_path)
	}

	/// The inverse of [`PostEffect::cooked`].
	pub fn source(&self) -> Self {
		self.map_shaders(source_path)
	}

	fn map_shaders(&self, f: impl Fn(&str) -> String) -> Self {
		let mut out = self.clone();
		for pass in &mut out.passes {
			pass.shader = f(&pass.shader);
		}
		out
	}

	pub fn to_bytes(&self) -> Vec<u8> {
		Blob::default().save(&MPOST_MAGIC, FORMAT_VERSION, 0, self)
	}

	pub fn from_bytes(buffer: &[u8]) -> Result<Self, AssetFileError> {
		Ok(Loaded::<Self>::load(buffer, &MPOST_MAGIC, FORMAT_VERSION)?.meta)
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	fn pass(shader: &str, inputs: &[&str], output: &str) -> PostPass {
		PostPass { shader: shader.to_string(), inputs: inputs.iter().map(|s| s.to_string()).collect(), output: output.to_string() }
	}

	fn effect(textures: Vec<PostTexture>, passes: Vec<PostPass>) -> PostEffect {
		PostEffect { stage: PostStage::Hdr, params: Vec::new(), textures, passes }
	}

	#[test]
	fn validation() {
		let tex = |name: &str, history| PostTexture { name: name.to_string(), history, ..Default::default() };
		let ok = effect(
			vec![tex("half", false), tex("accum", true)],
			vec![
				pass("a.frag.qw", &["color"], "half"),
				pass("b.frag.qw", &["half", "accum"], "accum"),
				pass("c.frag.qw", &["color", "accum", "depth"], "color"),
			],
		);
		assert_eq!(ok.validate(), Ok(()));
		let cooked = ok.cooked();
		assert_eq!(cooked.passes[0].shader, "a.frag.qw.mshader");
		assert_eq!(cooked.source(), ok);
		assert_eq!(cooked.validate(), Ok(()));
		assert_eq!(PostEffect::from_bytes(&cooked.to_bytes()).unwrap(), cooked);

		let bad = [
			effect(vec![], vec![]),
			effect(vec![tex("half", false)], vec![pass("a.frag.qw", &["half"], "color")]),
			effect(vec![tex("half", false)], vec![pass("a.frag.qw", &["color"], "half")]),
			effect(vec![], vec![pass("a.frag.qw", &["nope"], "color")]),
			effect(vec![], vec![pass("a.png", &["color"], "color")]),
			effect(vec![tex("color", false)], vec![pass("a.frag.qw", &[], "color")]),
			effect(vec![tex("h", true)], vec![pass("a.frag.qw", &[], "h"), pass("b.frag.qw", &["h"], "h"), pass("c.frag.qw", &[], "color")]),
		];
		for e in bad {
			assert!(e.validate().is_err(), "{e:?}");
		}
	}

	#[test]
	fn param_bytes() {
		let mut out = Vec::new();
		for v in [ParamValue::Float(1.0), ParamValue::Vec3([1.0, 2.0, 3.0]), ParamValue::Int(-2), ParamValue::Bool(true)] {
			v.write(&mut out);
		}
		assert_eq!(out.len(), 4 + 12 + 4 + 4);
		assert_eq!(&out[16..20], &(-2i32).to_le_bytes());
		assert_eq!(ParamValue::Int(0).with_array([2.6, 0.0, 0.0, 0.0]), ParamValue::Int(3));
	}
}
