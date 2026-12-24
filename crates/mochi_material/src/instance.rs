// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::{Arc, RwLock};
use crate::template::MaterialTemplate;
use crate::types::{BlendMode, PbrMaterialGpuData, PbrProperties};
use mochi_files::params::ShaderParam;
use mochi_math::{Vec3, Vec4};


static NEXT_INSTANCE_ID: AtomicU32 = AtomicU32::new(1);

pub struct MaterialInstance {
	id: u32,
	template: Arc<MaterialTemplate>,
	properties: RwLock<PbrProperties>,
	params: RwLock<Vec<ShaderParam>>,
	alpha_masked: bool,
	bounds_padding: f32,
	/// Made for one entity, not shared.
	own: bool,
	render_priority: AtomicI32,
	dirty: AtomicBool,
}

impl MaterialInstance {
	pub fn new(template: Arc<MaterialTemplate>, properties: PbrProperties, params: Vec<ShaderParam>, bounds_padding: f32) -> Arc<Self> {
		let id = NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed);
		let alpha_masked = matches!(template.blend_mode(), BlendMode::Masked { .. }) || properties.alpha_cutoff > 0.001;
		Arc::new(Self {
			id,
			template,
			properties: RwLock::new(properties),
			params: RwLock::new(params),
			alpha_masked,
			bounds_padding,
			own: false,
			render_priority: AtomicI32::new(0),
			dirty: AtomicBool::new(true),
		})
	}

	pub fn new_default(template: Arc<MaterialTemplate>) -> Arc<Self> {
		Self::new(template, PbrProperties::default(), Vec::new(), 0.0)
	}

	/// A copy for one entity, whose changes no other one gets.
	pub fn to_own(&self) -> Arc<Self> {
		Arc::new(Self {
			id: NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed),
			template: Arc::clone(&self.template),
			properties: RwLock::new(self.properties()),
			params: RwLock::new(self.params.read().unwrap().clone()),
			alpha_masked: self.alpha_masked,
			bounds_padding: self.bounds_padding,
			own: true,
			render_priority: AtomicI32::new(self.render_priority()),
			dirty: AtomicBool::new(true),
		})
	}

	pub fn is_own(&self) -> bool {
		self.own
	}

	pub fn id(&self) -> u32 {
		self.id
	}

	pub fn template(&self) -> &Arc<MaterialTemplate> {
		&self.template
	}

	pub fn blend_mode(&self) -> BlendMode {
		self.template.blend_mode()
	}

	/// Alpha-tested surface: excluded from the depth prepass and drawn with a depth-writing pipeline.
	pub fn is_alpha_masked(&self) -> bool {
		self.alpha_masked
	}

	/// How far the vertex shader moves vertices out of the mesh's bounds, in world units.
	pub fn bounds_padding(&self) -> f32 {
		self.bounds_padding
	}

	pub fn render_priority(&self) -> i32 {
		self.render_priority.load(Ordering::Relaxed)
	}

	pub fn set_render_priority(&self, priority: i32) {
		self.render_priority.store(priority, Ordering::Relaxed);
	}

	pub fn properties(&self) -> PbrProperties {
		self.properties.read().unwrap().clone()
	}

	pub fn set_base_color(&self, color: Vec4<f32>) {
		self.properties.write().unwrap().base_color = color;
		self.dirty.store(true, Ordering::Release);
	}

	pub fn set_roughness(&self, roughness: f32) {
		self.properties.write().unwrap().roughness = roughness;
		self.dirty.store(true, Ordering::Release);
	}

	pub fn set_metallic(&self, metallic: f32) {
		self.properties.write().unwrap().metallic = metallic;
		self.dirty.store(true, Ordering::Release);
	}

	pub fn set_emissive(&self, color: Vec3<f32>, intensity: f32) {
		let mut props = self.properties.write().unwrap();
		props.emissive = color;
		props.emissive_intensity = intensity;
		self.dirty.store(true, Ordering::Release);
	}

	/// The value of parameter `name` as up to four numbers.
	pub fn param(&self, name: &str) -> Option<[f32; 4]> {
		self.params.read().unwrap().iter().find(|p| p.name == name).map(|p| p.value.to_array())
	}

	/// False when the material has no parameter `name`.
	pub fn set_param(&self, name: &str, value: [f32; 4]) -> bool {
		let mut params = self.params.write().unwrap();
		let Some(param) = params.iter_mut().find(|p| p.name == name) else {
			return false;
		};
		param.value = param.value.with_array(value);
		self.dirty.store(true, Ordering::Release);
		true
	}

	/// The parameters as the shader reads them.
	pub fn param_bytes(&self) -> Vec<u8> {
		ShaderParam::bytes(&self.params.read().unwrap())
	}

	pub fn is_dirty(&self) -> bool {
		self.dirty.load(Ordering::Acquire)
	}

	pub fn take_dirty(&self) -> bool {
		self.dirty.swap(false, Ordering::AcqRel)
	}

	pub fn to_gpu_data(&self) -> PbrMaterialGpuData {
		self.properties.read().unwrap().to_gpu_data()
	}
}
