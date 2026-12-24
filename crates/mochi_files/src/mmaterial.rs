// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use serde::{Deserialize, Serialize};

use crate::MMATERIAL_MAGIC;
use crate::asset_path::{cooked_path, source_path};
use crate::container::{AssetFileError, Blob, Loaded};
use crate::params::ShaderParam;


const FORMAT_VERSION: u16 = 3;

/// Most bytes the parameters of a material take.
pub const MAX_PARAM_BYTES: usize = 512;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlphaMode {
	#[default]
	Opaque,
	Mask,
	Blend,
}

/// A PBR material. The source (`.mmaterial.ron`) names project files; the cooked `.mmaterial` names their cooked
/// files.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Material {
	pub base_color: [f32; 4],
	pub roughness: f32,
	pub metallic: f32,
	pub emissive: [f32; 3],
	pub alpha_mode: AlphaMode,
	/// Used with `AlphaMode::Mask`.
	pub alpha_cutoff: f32,
	pub double_sided: bool,
	pub base_color_texture: Option<String>,
	pub normal_texture: Option<String>,
	/// Occlusion (R), roughness (G) and metallic (B).
	pub orm_texture: Option<String>,
	pub emissive_texture: Option<String>,
	/// Shader file (or an entry point in it, `shaders/cloth.qw#silk`) whose fragment and vertex shader replace the
	/// standard ones.
	pub shader: Option<String>,
	/// Values of the project's own that `shader` reads (`params()` of the material in `mochi::mesh`).
	pub params: Vec<ShaderParam>,
	/// How far the vertex shader of `shader` moves vertices out of the mesh's bounds, in world units, so that the
	/// object is not culled while it is still in sight.
	pub bounds_padding: f32,
}

impl Default for Material {
	fn default() -> Self {
		Self {
			base_color: [1.0, 1.0, 1.0, 1.0],
			roughness: 1.0,
			metallic: 0.0,
			emissive: [0.0, 0.0, 0.0],
			alpha_mode: AlphaMode::Opaque,
			alpha_cutoff: 0.5,
			double_sided: false,
			base_color_texture: None,
			normal_texture: None,
			orm_texture: None,
			emissive_texture: None,
			shader: None,
			params: Vec::new(),
			bounds_padding: 0.0,
		}
	}
}

impl Material {
	pub fn textures(&self) -> [&Option<String>; 4] {
		[&self.base_color_texture, &self.normal_texture, &self.orm_texture, &self.emissive_texture]
	}

	/// Every file the material refers to.
	pub fn files(&self) -> Vec<&str> {
		self.textures().into_iter().chain([&self.shader]).filter_map(|p| p.as_deref()).filter(|p| !p.is_empty()).collect()
	}

	/// Checks the names and the size of the parameters.
	pub fn validate(&self) -> Result<(), String> {
		ShaderParam::check_names(&self.params)?;
		let size: usize = self.params.iter().map(|p| p.value.size()).sum();
		if size > MAX_PARAM_BYTES {
			return Err(format!("the parameters take {size} bytes; a material can have {MAX_PARAM_BYTES}"));
		}
		if !(self.bounds_padding >= 0.0 && self.bounds_padding.is_finite()) {
			return Err(format!("bounds_padding is {}; it must be zero or more", self.bounds_padding));
		}
		Ok(())
	}

	/// The material with its file references replaced by their cooked paths.
	pub fn cooked(&self) -> Self {
		let cook = |p: &Option<String>| p.as_deref().filter(|p| !p.is_empty()).map(cooked_path);
		Self {
			base_color_texture: cook(&self.base_color_texture),
			normal_texture: cook(&self.normal_texture),
			orm_texture: cook(&self.orm_texture),
			emissive_texture: cook(&self.emissive_texture),
			shader: cook(&self.shader),
			..self.clone()
		}
	}

	/// The inverse of [`Material::cooked`]: the material with cooked file references replaced by their project paths.
	pub fn source(&self) -> Self {
		let source = |p: &Option<String>| p.as_deref().filter(|p| !p.is_empty()).map(source_path);
		Self {
			base_color_texture: source(&self.base_color_texture),
			normal_texture: source(&self.normal_texture),
			orm_texture: source(&self.orm_texture),
			emissive_texture: source(&self.emissive_texture),
			shader: source(&self.shader),
			..self.clone()
		}
	}

	pub fn to_bytes(&self) -> Vec<u8> {
		Blob::default().save(&MMATERIAL_MAGIC, FORMAT_VERSION, 0, self)
	}

	pub fn from_bytes(buffer: &[u8]) -> Result<Self, AssetFileError> {
		Ok(Loaded::<Self>::load(buffer, &MMATERIAL_MAGIC, FORMAT_VERSION)?.meta)
	}
}
