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


const FORMAT_VERSION: u16 = 2;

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
	/// HDR color to the display image: the first enabled effect here tonemaps; without one the image is only copied.
	Tonemap,
	/// The tonemapped image, before anti-aliasing.
	Ldr,
}

impl PostStage {
	/// Whether the stage's image is HDR.
	pub fn is_hdr(self) -> bool {
		matches!(self, Self::Scene | Self::Hdr)
	}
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
	/// The format of the image the stage writes: 16-bit float RGBA at `Scene`/`Hdr`, the output format at
	/// `Tonemap`/`Ldr`.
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
	/// More than 1 makes a chain of up to this many levels, each half the size of the one before (the chain stops at
	/// 2x2). The name means level 0, except in passes that loop over the chain ([`PostPass::mips`]).
	pub mips: u32,
}

impl Default for PostTexture {
	fn default() -> Self {
		Self { name: String::new(), scale: 1.0, format: TextureFormat::Stage, history: false, mips: 1 }
	}
}

/// How a pass combines its result with what the output holds.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Blend {
	#[default]
	Replace,
	/// Adds to the output, which an earlier pass must have written.
	Add,
}

/// A pass that runs once per level of its output chain. Inputs naming that chain read the neighbouring level.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum MipLoop {
	/// Levels 1, 2, ... in order, each reading the level above it (larger).
	Down,
	/// Levels n-2, ..., 0 in order, each reading the level below it (smaller).
	Up,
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
	#[serde(default)]
	pub blend: Blend,
	#[serde(default)]
	pub mips: Option<MipLoop>,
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
	/// Textures from earlier effects this one can read, by their exported name; absent ones read as invalid inputs.
	#[serde(default)]
	pub imports: Vec<String>,
	pub passes: Vec<PostPass>,
	/// Textures later effects of the frame can import (their last-written image; level 0 of a chain).
	#[serde(default)]
	pub exports: Vec<String>,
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
			if !(1..=16).contains(&t.mips) || (t.mips > 1 && t.history) {
				return Err(format!("texture '{}': mips must be 1 to 16, and a chain cannot keep history", t.name));
			}
		}
		for (i, name) in self.imports.iter().enumerate() {
			if builtin.contains(&name.as_str()) || self.texture(name).is_some() || self.imports[..i].contains(name) {
				return Err(format!("import '{name}' collides with a texture or another import"));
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
			let output = self.texture(&pass.output);
			let looping = pass.mips.is_some();
			for input in &pass.inputs {
				let texture = self.texture(input);
				if !builtin.contains(&input.as_str()) && texture.is_none() && !self.imports.contains(input) {
					return Err(format!("{who}: reads unknown texture '{input}'"));
				}
				if texture.is_some_and(|t| !t.history) && !written.contains(&input.as_str()) {
					return Err(format!("{who}: reads '{input}' before a pass writes it"));
				}
				if *input == pass.output && output.is_some_and(|t| !t.history) && !looping {
					return Err(format!("{who}: reads and writes '{input}'"));
				}
			}
			if pass.output == INPUT_COLOR {
				if pass.blend == Blend::Add || looping {
					return Err(format!("{who}: cannot add to or loop over 'color'"));
				}
			} else {
				let Some(t) = output else {
					return Err(format!("{who}: writes unknown texture '{}'", pass.output));
				};
				if t.history && written.contains(&t.name.as_str()) {
					return Err(format!("{who}: history texture '{}' is written twice", t.name));
				}
				if (pass.blend == Blend::Add || looping) && !written.contains(&t.name.as_str()) {
					return Err(format!("{who}: adds to or loops over '{}' before a pass writes it", t.name));
				}
				if looping && t.mips < 2 {
					return Err(format!("{who}: loops over '{}', which is not a chain", t.name));
				}
			}
			written.push(&pass.output);
		}
		if !written.contains(&INPUT_COLOR) && self.exports.is_empty() {
			return Err("no pass writes 'color' and nothing is exported".to_string());
		}
		for name in &self.exports {
			if !written.contains(&name.as_str()) || self.texture(name).is_none() {
				return Err(format!("export '{name}' is not a texture a pass writes"));
			}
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
		PostPass {
			shader: shader.to_string(),
			inputs: inputs.iter().map(|s| s.to_string()).collect(),
			output: output.to_string(),
			blend: Blend::Replace,
			mips: None,
		}
	}

	fn effect(textures: Vec<PostTexture>, passes: Vec<PostPass>) -> PostEffect {
		PostEffect { stage: PostStage::Hdr, params: Vec::new(), textures, imports: Vec::new(), passes, exports: Vec::new() }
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
	fn chains_and_exports() {
		let chain = PostTexture { name: "chain".to_string(), scale: 0.5, mips: 6, ..Default::default() };
		let looped = |mips, blend| PostPass { mips: Some(mips), blend, ..pass("b.frag.qw", &["chain"], "chain") };
		let mut bloom = effect(
			vec![chain.clone()],
			vec![
				pass("a.frag.qw", &["color"], "chain"),
				looped(MipLoop::Down, Blend::Replace),
				looped(MipLoop::Up, Blend::Add),
				pass("c.frag.qw", &["color", "chain"], "color"),
			],
		);
		bloom.exports = vec!["chain".to_string()];
		assert_eq!(bloom.validate(), Ok(()));

		let mut tonemap = effect(vec![], vec![pass("t.frag.qw", &["color", "bloom"], "color")]);
		assert!(tonemap.validate().is_err());
		tonemap.imports = vec!["bloom".to_string()];
		assert_eq!(tonemap.validate(), Ok(()));

		let early_loop = effect(vec![chain.clone()], vec![looped(MipLoop::Down, Blend::Replace), pass("c.frag.qw", &[], "color")]);
		assert!(early_loop.validate().is_err());
		let add_color = effect(vec![], vec![PostPass { blend: Blend::Add, ..pass("c.frag.qw", &[], "color") }]);
		assert!(add_color.validate().is_err());
		let mut bad_export = effect(vec![], vec![pass("c.frag.qw", &[], "color")]);
		bad_export.exports = vec!["nope".to_string()];
		assert!(bad_export.validate().is_err());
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
