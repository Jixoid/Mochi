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
use crate::params::ShaderParam;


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
	/// Fragment shader (QW code or a post-process `.mshader.ron`).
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
	pub params: Vec<ShaderParam>,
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
	pub fn param(&self, name: &str) -> Option<&ShaderParam> {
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
		ShaderParam::check_names(&self.params)?;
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
				pass("shaders/a.qw", &["color"], "half"),
				pass("shaders/b.qw", &["half", "accum"], "accum"),
				pass("shaders/c.qw", &["color", "accum", "depth"], "color"),
			],
		);
		assert_eq!(ok.validate(), Ok(()));
		let cooked = ok.cooked();
		assert_eq!(cooked.passes[0].shader, "shaders/a.qw.mshader");
		assert_eq!(cooked.source(), ok);
		assert_eq!(cooked.validate(), Ok(()));
		assert_eq!(PostEffect::from_bytes(&cooked.to_bytes()).unwrap(), cooked);

		let bad = [
			effect(vec![], vec![]),
			effect(vec![tex("half", false)], vec![pass("shaders/a.qw", &["half"], "color")]),
			effect(vec![tex("half", false)], vec![pass("shaders/a.qw", &["color"], "half")]),
			effect(vec![], vec![pass("shaders/a.qw", &["nope"], "color")]),
			effect(vec![], vec![pass("a.png", &["color"], "color")]),
			effect(vec![tex("color", false)], vec![pass("shaders/a.qw", &[], "color")]),
			effect(vec![tex("h", true)], vec![pass("shaders/a.qw", &[], "h"), pass("shaders/b.qw", &["h"], "h"), pass("shaders/c.qw", &[], "color")]),
		];
		for e in bad {
			assert!(e.validate().is_err(), "{e:?}");
		}
	}

	#[test]
	fn chains_and_exports() {
		let chain = PostTexture { name: "chain".to_string(), scale: 0.5, mips: 6, ..Default::default() };
		let looped = |mips, blend| PostPass { mips: Some(mips), blend, ..pass("shaders/b.qw", &["chain"], "chain") };
		let mut bloom = effect(
			vec![chain.clone()],
			vec![
				pass("shaders/a.qw", &["color"], "chain"),
				looped(MipLoop::Down, Blend::Replace),
				looped(MipLoop::Up, Blend::Add),
				pass("shaders/c.qw", &["color", "chain"], "color"),
			],
		);
		bloom.exports = vec!["chain".to_string()];
		assert_eq!(bloom.validate(), Ok(()));

		let mut tonemap = effect(vec![], vec![pass("shaders/t.qw", &["color", "bloom"], "color")]);
		assert!(tonemap.validate().is_err());
		tonemap.imports = vec!["bloom".to_string()];
		assert_eq!(tonemap.validate(), Ok(()));

		let early_loop = effect(vec![chain.clone()], vec![looped(MipLoop::Down, Blend::Replace), pass("shaders/c.qw", &[], "color")]);
		assert!(early_loop.validate().is_err());
		let add_color = effect(vec![], vec![PostPass { blend: Blend::Add, ..pass("shaders/c.qw", &[], "color") }]);
		assert!(add_color.validate().is_err());
		let mut bad_export = effect(vec![], vec![pass("shaders/c.qw", &[], "color")]);
		bad_export.exports = vec!["nope".to_string()];
		assert!(bad_export.validate().is_err());
	}
}
