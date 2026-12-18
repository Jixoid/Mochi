// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mochi_except::*;
use mochi_files::masset::{
	AlphaMode, AnimationInterpolation, AnimationPath, IndexFormat, MAssetReader, Position, SubmeshDesc, TextureDesc, TextureFormat,
	VertexAttr, VertexSkin, VertexUv1,
};
use mochi_files::mprefab::{MPrefabData, MPrefabReader};
use mochi_files::mscene::{
	BodyType, ColliderShape, Component, EntityRecord, MSceneData, MSceneReader, ParticleBlendMode, ParticleEmitterDesc,
	ParticleSimulationSpace,
};
use mochi_material::{MaterialInstance, PbrProperties, TextureManager};
use mochi_math::{Quat, Transform, Vec3, Vec4};
use mochi_rendering::RenderingSystem;
use mochi_rhi as rhi;
use mochi_animation::{AnimChannelPath, AnimGraph, AnimInterpolation, AnimationChannel, AnimationClip, AnimationPlayer, Animator, RigNode, RigSkin, Skeleton, SkeletonRig, mat3x4_to_mat4x4};
use mochi_audio::{Attenuation, AudioListener, AudioSource};
use mochi_physics::{
	BodyKind, BoxCollider, CapsuleCollider, CharacterController, ColliderMaterial, DistanceJoint, FixedJoint, HingeJoint, RigidBody, SphereCollider,
	SpringJoint,
};
use mochi_rendering::{Camera, DirectionalLight, Mesh, MeshRenderer, ParticleEmitter, ParticleEmitterSettings, PointLight, SpotLight, SubmeshPart, Vertex};
use mochi_ecs::{EntityId, LocalTransform, Name, Scene};
use mochi_script::{ScriptComponent, ScriptSlot};

use crate::source::{AssetError, AssetSource, DirSource, PakSource};


#[derive(Clone)]
pub struct LoadedModel {
	pub submeshes: Vec<(Arc<Mesh>, Arc<MaterialInstance>)>,
	pub materials: Vec<Arc<MaterialInstance>>,
	pub submesh_skins: Vec<Option<usize>>,
	pub rig: Option<Arc<SkeletonRig>>,
	pub joint_count: Option<usize>,
}


/// GPU textures keyed by content, so an image cooked into several assets is uploaded once
#[derive(Default)]
struct SharedTextures {
	by_content: HashMap<u64, u32>,
	/// id -> (content key, asset references)
	refs: HashMap<u32, (u64, u32)>,
}

impl SharedTextures {
	fn content_key(tex: &TextureDesc, data: &[u8]) -> u64 {
		use std::hash::{Hash, Hasher};
		let mut h = std::hash::DefaultHasher::new();
		(tex.width, tex.height, tex.mip_levels, std::mem::discriminant(&tex.format)).hash(&mut h);
		h.write(data);
		h.finish()
	}

	#[allow(clippy::too_many_arguments)]
	fn acquire(
		&mut self,
		tex_mng: &mut TextureManager,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		tex: &TextureDesc,
		data: &[u8],
	) -> u32 {
		let key = Self::content_key(tex, data);
		if let Some(&id) = self.by_content.get(&key)
			&& let Some((_, count)) = self.refs.get_mut(&id)
		{
			*count += 1;
			return id;
		}
		let mips = texture_mip_slices(tex, data);
		let id = tex_mng.load_texture_mips(device, alloc, uploader, tex.width, tex.height, texture_format_to_rhi(tex.format), &mips);
		self.by_content.insert(key, id);
		self.refs.insert(id, (key, 1));
		id
	}

	fn release(&mut self, tex_mng: &mut TextureManager, device: &dyn rhi::Device, id: u32) {
		if let Some((key, count)) = self.refs.get_mut(&id) {
			*count -= 1;
			if *count > 0 {
				return;
			}
			let key = *key;
			self.refs.remove(&id);
			self.by_content.remove(&key);
		}
		tex_mng.release(device, id);
	}
}

#[derive(Clone)]
pub struct LoadedShaderCode {
	pub spirv: Arc<Vec<u8>>,
	pub dxil: Arc<Vec<u8>>,
}

impl LoadedShaderCode {
	pub fn for_format(&self, format: rhi::ShaderFormat) -> &[u8] {
		match format {
			rhi::ShaderFormat::Spirv => &self.spirv,
			rhi::ShaderFormat::Dxil => &self.dxil,
		}
	}
}

pub struct AssetManager {
	source: Box<dyn AssetSource>,
	shared_textures: SharedTextures,
	models: HashMap<String, Arc<LoadedModel>>,
	textures: HashMap<String, u32>,
	shaders: std::sync::RwLock<HashMap<String, LoadedShaderCode>>,
	/// GPU textures uploaded per asset path, so they can be released when the asset is dropped or re-cooked
	owned_textures: HashMap<String, Vec<u32>>,
	anim_graphs: HashMap<String, Arc<AnimGraph>>,
}

impl AssetManager {
	pub fn from_dir(target_dir: impl Into<PathBuf>) -> Self {
		Self::from_source(Box::new(DirSource::new(target_dir)))
	}

	pub fn from_pak_file(path: impl AsRef<Path>) -> Result<Self, AssetError> {
		Ok(Self::from_source(Box::new(PakSource::from_file(path)?)))
	}

	pub fn from_pak_files(paths: &[PathBuf]) -> Result<Self, AssetError> {
		Ok(Self::from_source(Box::new(PakSource::from_files(paths)?)))
	}

	pub fn from_pak_bytes(buffer: Vec<u8>) -> Result<Self, AssetError> {
		Ok(Self::from_source(Box::new(PakSource::from_bytes(buffer)?)))
	}

	pub fn from_source(source: Box<dyn AssetSource>) -> Self {
		Self {
			source,
			shared_textures: SharedTextures::default(),
			models: HashMap::new(),
			textures: HashMap::new(),
			shaders: std::sync::RwLock::new(HashMap::new()),
			owned_textures: HashMap::new(),
			anim_graphs: HashMap::new(),
		}
	}

	pub fn source(&self) -> &dyn AssetSource {
		self.source.as_ref()
	}

	pub fn read_bytes(&self, path: &str) -> Result<Vec<u8>, AssetError> {
		self.source.read(path)
	}

	pub fn clear_cache(&mut self) {
		self.models.clear();
		self.textures.clear();
		self.anim_graphs.clear();
		if let Ok(mut s) = self.shaders.write() {
			s.clear();
		}
	}

	/// Loads (and caches) a cooked `.manimgraph`.
	pub fn load_anim_graph(&mut self, path: &str) -> Result<Arc<AnimGraph>, AssetError> {
		if let Some(g) = self.anim_graphs.get(path) {
			return Ok(Arc::clone(g));
		}
		let bytes = self.source.read(path)?;
		let graph = mochi_files::manimgraph::AnimGraphDesc::from_bytes(&bytes)
			.and_then(|desc| AnimGraph::new(&desc))
			.map_err(|e| AssetError::Runtime(format!("animation graph '{path}': {e}")))?;
		let graph = Arc::new(graph);
		self.anim_graphs.insert(path.to_string(), Arc::clone(&graph));
		Ok(graph)
	}

	pub fn load_shader_code(&self, path: &str) -> Result<LoadedShaderCode, AssetError> {
		let norm_path = if let Some(stem) = path.strip_suffix(".masset.ron") {
			format!("{stem}.masset")
		} else {
			path.to_string()
		};

		if let Ok(cache) = self.shaders.read()
			&& let Some(code) = cache.get(&norm_path)
		{
			return Ok(code.clone());
		}

		let bytes = self.source.read(&norm_path)?;
		let reader = MAssetReader::load(&bytes)?;
		let shader_desc = reader
			.meta()
			.shaders
			.first()
			.ok_or_else(|| AssetError::Runtime(format!("Asset '{norm_path}' contains no shaders")))?;
		let code = LoadedShaderCode {
			spirv: Arc::new(reader.blob(shader_desc.spirv).to_vec()),
			dxil: Arc::new(reader.blob(shader_desc.dxil).to_vec()),
		};

		if let Ok(mut cache) = self.shaders.write() {
			cache.insert(norm_path, code.clone());
		}
		Ok(code)
	}

	pub fn load_shader_spirv(&self, path: &str) -> Result<Arc<Vec<u8>>, AssetError> {
		Ok(self.load_shader_code(path)?.spirv)
	}

	pub fn resolve_post_process_shaders(&self, pp: &mut mochi_rendering::PostProcessSettings) {
		for stage in &mut pp.custom_stages {
			if stage.shader_asset.is_empty() {
				stage.spirv = None;
				stage.dxil = None;
				continue;
			}
			match self.load_shader_code(&stage.shader_asset) {
				Ok(code) => {
					stage.spirv = (!code.spirv.is_empty()).then_some(code.spirv);
					stage.dxil = (!code.dxil.is_empty()).then_some(code.dxil);
				}
				Err(err) => {
					mochi_except::mochi_warn!("Failed to load custom post-process shader '{}': {err}", stage.shader_asset);
					stage.spirv = None;
					stage.dxil = None;
				}
			}
		}
	}

	/// Drops the cached asset at `path` and frees its GPU textures. The GPU must be idle and no scene may still use it
	pub fn release(&mut self, path: &str, device: &dyn rhi::Device, rendering: &mut RenderingSystem) {
		self.models.remove(path);
		self.textures.remove(path);
		if let Some(ids) = self.owned_textures.remove(path)
			&& let Some(tex_mng) = rendering.texture_manager_mut()
		{
			for id in ids {
				self.shared_textures.release(tex_mng, device, id);
			}
		}
	}

	pub fn release_all(&mut self, device: &dyn rhi::Device, rendering: &mut RenderingSystem) {
		let paths: Vec<String> = self.owned_textures.keys().cloned().collect();
		for path in paths {
			self.release(&path, device, rendering);
		}
		self.clear_cache();
	}

	pub fn loaded_paths(&self) -> impl Iterator<Item = &str> {
		self.owned_textures.keys().map(String::as_str)
	}

	pub fn load_texture(
		&mut self,
		path: &str,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		rendering: &mut RenderingSystem,
	) -> Result<u32, AssetError> {
		if let Some(&id) = self.textures.get(path) {
			return Ok(id);
		}
		let bytes = self.source.read(path)?;
		let reader = MAssetReader::load(&bytes)?;
		let tex = reader
			.meta()
			.textures
			.first()
			.ok_or_else(|| AssetError::Runtime(format!("Texture asset '{path}' contains no textures")))?;
		let tex_mng = rendering
			.texture_manager_mut()
			.ok_or_else(|| AssetError::Runtime("TextureManager not initialized".into()))?;
		let id = self.shared_textures.acquire(tex_mng, device, alloc, uploader, tex, reader.blob(tex.data));
		self.textures.insert(path.to_string(), id);
		self.owned_textures.insert(path.to_string(), vec![id]);
		Ok(id)
	}

	/// Loads a cooked `.masset` HDRI environment texture (`TextureFormat::Rgba16F`) into the GPU texture heap.
	pub fn load_hdri_texture(
		&mut self,
		path: &str,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		rendering: &mut RenderingSystem,
	) -> Result<u32, AssetError> {
		if let Some(&id) = self.textures.get(path) {
			return Ok(id);
		}
		let bytes = self.source.read(path)?;
		let reader = MAssetReader::load(&bytes)?;
		let meta = reader.meta();
		let tex = meta
			.textures
			.first()
			.ok_or_else(|| AssetError::Runtime(format!("HDRI asset '{path}' contains no textures")))?;
		let data = reader.blob(tex.data);
		let rhi_fmt = texture_format_to_rhi(tex.format);
		let tex_mng = rendering
			.texture_manager_mut()
			.ok_or_else(|| AssetError::Runtime("TextureManager not initialized".into()))?;
		let id = tex_mng.load_texture_mips(device, alloc, uploader, tex.width, tex.height, rhi_fmt, &[data]);
		self.textures.insert(path.to_string(), id);
		self.owned_textures.insert(path.to_string(), vec![id]);
		Ok(id)
	}

	/// .masset
	pub fn load_model(
		&mut self,
		path: &str,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		rendering: &mut RenderingSystem,
	) -> Result<Arc<LoadedModel>, AssetError> {
		if let Some(cached) = self.models.get(path) {
			return Ok(Arc::clone(cached));
		}

		let template = rendering
			.default_template()
			.ok_or_else(|| AssetError::Runtime("Default MaterialTemplate not available in RenderingSystem".into()))?;
		let transparent_template = rendering
			.transparent_template()
			.ok_or_else(|| AssetError::Runtime("Transparent MaterialTemplate not available in RenderingSystem".into()))?;

		let bytes = self.source.read(path)?;
		let reader = MAssetReader::load(&bytes)?;
		let meta = reader.meta();

		// Dokuları GPU'ya yükle
		let mut tex_ids = Vec::with_capacity(meta.textures.len());
		if let Some(tex_mng) = rendering.texture_manager_mut() {
			for tex in &meta.textures {
				let id = self.shared_textures.acquire(tex_mng, device, alloc, uploader, tex, reader.blob(tex.data));
				tex_ids.push(id);
			}
		}

		// Materyal örneklerini oluştur
		let mut mat_instances: Vec<Arc<MaterialInstance>> = Vec::with_capacity(meta.materials.len());
		for mat in &meta.materials {
			let mut props = PbrProperties {
				base_color: Vec4::new_with(mat.base_color[0], mat.base_color[1], mat.base_color[2], mat.base_color[3]),
				roughness: mat.roughness,
				metallic: mat.metallic,
				emissive: Vec3::new(mat.emissive[0], mat.emissive[1], mat.emissive[2]),
				emissive_intensity: if mat.emissive != [0.0, 0.0, 0.0] { 1.0 } else { 0.0 },
				alpha_cutoff: if mat.alpha_mode == AlphaMode::Mask { mat.alpha_cutoff } else { 0.0 },
				..Default::default()
			};

			if let Some(id) = mat.base_color_texture.and_then(|i| tex_ids.get(i as usize).copied()) {
				props.albedo_texture_id = Some(id);
			}
			if let Some(id) = mat.normal_texture.and_then(|i| tex_ids.get(i as usize).copied()) {
				props.normal_texture_id = Some(id);
			}
			if let Some(id) = mat.metallic_roughness_texture.and_then(|i| tex_ids.get(i as usize).copied()) {
				props.orm_texture_id = Some(id);
			}
			if let Some(id) = mat.emissive_texture.and_then(|i| tex_ids.get(i as usize).copied()) {
				props.emissive_texture_id = Some(id);
			}

			let is_transparent = mat.alpha_mode == AlphaMode::Blend || mat.base_color[3] < 0.999;
			let mut chosen_template = if is_transparent {
				Arc::clone(&transparent_template)
			} else {
				Arc::clone(&template)
			};

			if let Some(shader_path) = mat.shader_asset.as_deref().filter(|s| !s.is_empty()) {
				let shader_fmt = rendering.gpu().device.shader_format();
				match self.load_shader_code(shader_path) {
					Ok(code) => {
						let bytecode = code.for_format(shader_fmt);
						if bytecode.is_empty() {
							mochi_except::mochi_warn!("Custom object shader '{shader_path}' has no bytecode for {shader_fmt:?}");
						} else {
							match rendering.get_or_create_custom_material_template(bytecode, is_transparent) {
								Ok(custom_tpl) => chosen_template = custom_tpl,
								Err(err) => {
									mochi_except::mochi_warn!("Failed to build custom object shader '{shader_path}': {err}");
								}
							}
						}
					}
					Err(err) => {
						mochi_except::mochi_warn!("Failed to load custom object shader '{shader_path}': {err}");
					}
				}
			}

			mat_instances.push(MaterialInstance::new(chosen_template, props));
		}

		let fallback_mat = MaterialInstance::new_default(Arc::clone(&template));

		// Submesh GPU buffer'larını oluştur
		let mut submeshes = Vec::with_capacity(meta.submeshes.len());
		for sub in &meta.submeshes {
			let mesh = build_mesh_from_submesh(alloc, uploader, &reader, sub);
			let mat = mat_instances
				.get(sub.material_index as usize)
				.cloned()
				.unwrap_or_else(|| Arc::clone(&fallback_mat));
			submeshes.push((mesh, mat));
		}

		let joint_count = meta.skins.first().map(|s| s.joint_node_indices.len());
		let rig = build_skeleton_rig(&reader);
		let mut submesh_skins: Vec<Option<usize>> = vec![None; submeshes.len()];
		if rig.is_some() {
			for node in &meta.nodes {
				if let Some(sk) = node.skin_index {
					for &sub_idx in &node.submesh_indices {
						if let Some(slot) = submesh_skins.get_mut(sub_idx as usize) {
							*slot = Some(sk as usize);
						}
					}
				}
			}
			for (idx, sub) in meta.submeshes.iter().enumerate() {
				if sub.skin.is_some() && submesh_skins[idx].is_none() && !meta.skins.is_empty() {
					submesh_skins[idx] = Some(0);
				}
			}
		}

		let loaded = Arc::new(LoadedModel {
			submeshes,
			materials: mat_instances,
			submesh_skins,
			rig,
			joint_count,
		});
		self.models.insert(path.to_string(), Arc::clone(&loaded));
		self.owned_textures.insert(path.to_string(), tex_ids);
		Ok(loaded)
	}

	/// Standalone material `.masset` loader (returns the first `MaterialInstance`).
	pub fn load_material(
		&mut self,
		path: &str,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		rendering: &mut RenderingSystem,
	) -> Result<Arc<MaterialInstance>, AssetError> {
		let model = self.load_model(path, device, alloc, uploader, rendering)?;
		model
			.materials
			.first()
			.cloned()
			.ok_or_else(|| AssetError::Runtime(format!("Asset '{path}' contains no materials")))
	}

	/// .mscene
	pub fn load_scene(
		&mut self,
		path: &str,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		rendering: &mut RenderingSystem,
		scene: &mut Scene,
	) -> Result<MSceneData, AssetError> {
		let bytes = self.source.read(path)?;
		let data = self
			.load_scene_bytes_tracked(&bytes, device, alloc, uploader, rendering, scene)
			.map(|(data, _)| data)?;
		mochi_nav::set_navmesh(scene, None);
		if data.settings.navigation.is_some() {
			let nav_path = mochi_files::mscene::navmesh_path_for_scene(path);
			match self.source.read(&nav_path).map(|b| mochi_nav::NavMesh::from_bytes(&b)) {
				Ok(Ok(nav)) => mochi_nav::set_navmesh(scene, Some(nav)),
				Ok(Err(e)) => mochi_error!("Navmesh '{nav_path}': {e}"),
				Err(e) => mochi_warn!("Scene has navigation enabled but '{nav_path}' is missing ({e}); run `mochi compile`"),
			}
		}
		Ok(data)
	}

	/// Bellek içi binary `.mscene` verisini sahneye yükler ve her entity için spawn edilen ECS entity'lerini döndürür.
	pub fn load_scene_bytes_tracked(
		&mut self,
		bytes: &[u8],
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		rendering: &mut RenderingSystem,
		scene: &mut Scene,
	) -> Result<(MSceneData, Vec<Vec<mochi_ecs::Entity>>), AssetError> {
		let reader = MSceneReader::load(bytes)?;
		let data = reader.data().clone();
		*mochi_rendering::environment_mut(scene.world_mut()) = mochi_rendering::AmbientLight(data.settings.ambient_color);
		let mut pp = post_process_from_desc(&data.settings.post_process);
		self.resolve_post_process_shaders(&mut pp);
		*mochi_rendering::environment_mut(scene.world_mut()) = pp;
		*mochi_rendering::environment_mut(scene.world_mut()) = fog_from_desc(&data.settings.fog);

		let sky = &data.settings.sky;
		*mochi_rendering::environment_mut(scene.world_mut()) = mochi_rendering::SkySettings {
			mode: match sky.mode {
				mochi_files::mscene::SkyMode::SolidColor => mochi_rendering::SkyMode::SolidColor,
				mochi_files::mscene::SkyMode::Procedural => mochi_rendering::SkyMode::Procedural,
				mochi_files::mscene::SkyMode::Hdri => mochi_rendering::SkyMode::Hdri,
			},
			hdri_path: sky.hdri_path.clone(),
			ibl_intensity: sky.ibl_intensity,
			sky_intensity: sky.sky_intensity,
			rotation_deg: sky.rotation_deg,
			sync_with_directional_light: sky.sync_with_directional_light,
			sun_elevation_deg: sky.sun_elevation_deg,
			sun_azimuth_deg: sky.sun_azimuth_deg,
			sun_intensity: sky.sun_intensity,
			sun_size_deg: sky.sun_size_deg,
			rayleigh_scale: sky.rayleigh_scale,
			mie_scale: sky.mie_scale,
			ground_color: sky.ground_color,
		};

		if sky.mode == mochi_files::mscene::SkyMode::Hdri && !sky.hdri_path.is_empty() {
			match self.load_hdri_texture(&sky.hdri_path, device, alloc, uploader, rendering) {
				Ok(tex_id) => rendering.set_hdri_equirect_tex(Some(tex_id)),
				Err(err) => {
					mochi_error!("Failed to load HDRI environment '{}': {err}", sky.hdri_path);
					rendering.set_hdri_equirect_tex(None);
				}
			}
		} else {
			rendering.set_hdri_equirect_tex(None);
		}

		let spawned_map = self.spawn_entity_records(
			&data.assets,
			&data.scripts,
			&data.entities,
			None,
			device,
			alloc,
			uploader,
			rendering,
			scene,
		);

		Ok((data, spawned_map))
	}

	/// Loads a cooked `.mprefab` from VFS and instantiates it into `scene` at `(position, rotation)`.
	/// Returns `(root_entity, all_spawned_entities)`.
	#[allow(clippy::too_many_arguments)]
	pub fn instantiate_prefab(
		&mut self,
		path: &str,
		position: Vec3<f32>,
		rotation: Quat<f32>,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		rendering: &mut RenderingSystem,
		scene: &mut Scene,
	) -> Result<(mochi_ecs::Entity, Vec<mochi_ecs::Entity>), AssetError> {
		let cooked_path = path
			.strip_suffix(".mprefab.ron")
			.map(|s| format!("{s}.mprefab"))
			.unwrap_or_else(|| path.to_string());
		let bytes = self.source.read(&cooked_path)?;
		self.instantiate_prefab_bytes(&bytes, position, rotation, device, alloc, uploader, rendering, scene)
	}

	/// Instantiates an in-memory binary `.mprefab` into `scene` at `(position, rotation)`.
	#[allow(clippy::too_many_arguments)]
	pub fn instantiate_prefab_bytes(
		&mut self,
		bytes: &[u8],
		position: Vec3<f32>,
		rotation: Quat<f32>,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		rendering: &mut RenderingSystem,
		scene: &mut Scene,
	) -> Result<(mochi_ecs::Entity, Vec<mochi_ecs::Entity>), AssetError> {
		let reader = MPrefabReader::load(bytes)?;
		let data: MPrefabData = reader.data().clone();
		let spawned_map = self.spawn_entity_records(
			&data.assets,
			&data.scripts,
			&data.entities,
			Some((position, rotation)),
			device,
			alloc,
			uploader,
			rendering,
			scene,
		);

		let all_entities: Vec<mochi_ecs::Entity> = spawned_map.iter().flatten().copied().collect();
		let root = spawned_map
			.first()
			.and_then(|v| v.first().copied())
			.ok_or_else(|| AssetError::Runtime(format!("Prefab '{}' spawned no root entity", data.name)))?;
		Ok((root, all_entities))
	}

	#[allow(clippy::too_many_arguments)]
	fn spawn_entity_records(
		&mut self,
		assets: &[String],
		scripts: &[String],
		entities: &[EntityRecord],
		root_override: Option<(Vec3<f32>, Quat<f32>)>,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		rendering: &mut RenderingSystem,
		scene: &mut Scene,
	) -> Vec<Vec<mochi_ecs::Entity>> {
		// Asset ön-tablosundaki tüm modelleri yükle ve önbelleğe al
		let mut loaded_assets: Vec<Option<Arc<LoadedModel>>> = Vec::with_capacity(assets.len());
		for asset_path in assets {
			match self.load_model(asset_path, device, alloc, uploader, rendering) {
				Ok(model) => loaded_assets.push(Some(model)),
				Err(err) => {
					mochi_error!("Failed to load asset '{asset_path}': {err}");
					loaded_assets.push(None);
				}
			}
		}

		let mut spawned_map: Vec<Vec<mochi_ecs::Entity>> = Vec::with_capacity(entities.len());
		let ids: Vec<EntityId> = entities.iter().map(|_| EntityId::new()).collect();

		// Entity'leri sahneye spawn et
		for (rec_idx, entity_rec) in entities.iter().enumerate() {
			let mut transform = LocalTransform(Transform {
				translation: Vec3::new(
					entity_rec.transform.translation[0],
					entity_rec.transform.translation[1],
					entity_rec.transform.translation[2],
				),
				rotation: Quat::new(
					entity_rec.transform.rotation[0],
					entity_rec.transform.rotation[1],
					entity_rec.transform.rotation[2],
					entity_rec.transform.rotation[3],
				),
				scale: Vec3::new(
					entity_rec.transform.scale[0],
					entity_rec.transform.scale[1],
					entity_rec.transform.scale[2],
				),
			});

			if rec_idx == 0
				&& let Some((pos, rot)) = root_override
			{
				transform.0.translation = pos;
				transform.0.rotation = rot;
			}

			let mesh_comp = entity_rec.components.iter().find_map(|c| match *c {
				Component::MeshRenderer {
					asset_id,
					is_visible,
					cast_shadows,
					material_override,
				} => Some((asset_id, is_visible, cast_shadows, material_override)),
				_ => None,
			});

			let spawned_entities: Vec<mochi_ecs::Entity> = if let Some((asset_id, is_visible, cast_shadows, material_override)) = mesh_comp {
				let mut spawned = Vec::new();
				let override_mat = material_override
					.and_then(|mat_id| loaded_assets.get(mat_id as usize)?.as_ref())
					.and_then(|m| m.materials.first().cloned());
				if let Some(Some(model)) = loaded_assets.get(asset_id as usize) {
					for (sub_idx, (mesh, mat)) in model.submeshes.iter().enumerate() {
						let chosen_mat = override_mat.as_ref().unwrap_or(mat);
						let mut renderer = MeshRenderer::new(Arc::clone(mesh), Arc::clone(chosen_mat));
						renderer.is_visible = is_visible;
						renderer.cast_shadows = cast_shadows;

						// Only the first submesh carries the record's transform; the others are identity children of it.
						let transform = if sub_idx == 0 { transform } else { LocalTransform::default() };
						let entity = if let (Some(rig), Some(skin_idx)) = (&model.rig, model.submesh_skins.get(sub_idx).copied().flatten()) {
							let jc = rig.skins.get(skin_idx).map(|s| s.joint_node_indices.len()).unwrap_or(0);
							let mut skel = Skeleton::new(jc);
							let mut player = AnimationPlayer::new(Arc::clone(rig), skin_idx);
							player.evaluate(0.0, &mut skel);
							scene.spawn((transform, renderer, skel, player))
						} else if let Some(jc) = model.joint_count {
							scene.spawn((transform, renderer, Skeleton::new(jc)))
						} else {
							scene.spawn((transform, renderer))
						};
						if let Some(&owner) = spawned.first() {
							let _ = scene.world_mut().insert_one(entity, SubmeshPart);
							scene.set_parent(entity, owner);
						}
						spawned.push(entity);
					}
				}
				spawned
			} else {
				vec![scene.spawn((transform,))]
			};

			for (part_idx, &entity) in spawned_entities.iter().enumerate() {
				if part_idx > 0 {
					// Skinned parts need their own animator to pose their skeleton; nothing else is duplicated.
					for comp in &entity_rec.components {
						if let Component::Animator { graph } = comp
							&& !graph.is_empty()
							&& let Some((rig, skin)) = scene
								.world()
								.get::<&AnimationPlayer>(entity)
								.ok()
								.map(|p| (Arc::clone(&p.rig), p.skin_index))
							&& let Ok(g) = self.load_anim_graph(graph)
						{
							let _ = scene.world_mut().insert_one(entity, Animator::new(g, rig, skin));
						}
					}
					continue;
				}
				if !entity_rec.name.is_empty() {
					let _ = scene.world_mut().insert_one(entity, Name::new(entity_rec.name.clone()));
				}
				let _ = scene.world_mut().insert_one(entity, ids[rec_idx]);

				for comp in &entity_rec.components {
					match comp {
						Component::Camera {
							fov_deg,
							near,
							far,
							is_active,
							clear_color,
						} => {
							let mut cam = Camera::new(*fov_deg, *near, *far);
							cam.is_active = *is_active;
							cam.clear_color = Vec4::new_with(clear_color[0], clear_color[1], clear_color[2], clear_color[3]);
							let _ = scene.world_mut().insert_one(entity, cam);
						}
						Component::DirectionalLight {
							color,
							intensity,
							direction,
							cast_shadows,
						} => {
							let _ = scene.world_mut().insert_one(
								entity,
								DirectionalLight {
									color: Vec3::new(color[0], color[1], color[2]),
									intensity: *intensity,
									direction: Vec3::new(direction[0], direction[1], direction[2]).normalize(),
									cast_shadows: *cast_shadows,
								},
							);
						}
						Component::PointLight {
							color,
							intensity,
							radius,
							cast_shadows,
						} => {
							let _ = scene.world_mut().insert_one(
								entity,
								PointLight {
									color: Vec3::new(color[0], color[1], color[2]),
									intensity: *intensity,
									radius: *radius,
									cast_shadows: *cast_shadows,
								},
							);
						}
						Component::SpotLight {
							color,
							intensity,
							radius,
							inner_cone_angle_deg,
							outer_cone_angle_deg,
							cast_shadows,
						} => {
							let _ = scene.world_mut().insert_one(
								entity,
								SpotLight {
									color: Vec3::new(color[0], color[1], color[2]),
									intensity: *intensity,
									radius: *radius,
									inner_cone_angle_deg: *inner_cone_angle_deg,
									outer_cone_angle_deg: *outer_cone_angle_deg,
									cast_shadows: *cast_shadows,
								},
							);
						}
						Component::Script { script_id, is_active } => {
							if let Some(script_rel) = scripts.get(*script_id as usize) {
								let script_path = match self.source.root_dir() {
									Some(root) => root.join(script_rel).to_string_lossy().to_string(),
									None => script_rel.clone(),
								};
								let slot = ScriptSlot {
									path: script_path,
									is_active: *is_active,
								};
								let world = scene.world_mut();
								if let Ok(mut existing) = world.get::<&mut ScriptComponent>(entity) {
									existing.push(slot);
								} else {
									let _ = world.insert_one(entity, ScriptComponent { slots: vec![slot] });
								}
							}
						}
						Component::RigidBody {
							body_type,
							mass,
							linear_damping,
							angular_damping,
							gravity_scale,
							use_ccd,
						} => {
							let body = RigidBody {
								kind: match body_type {
									BodyType::Static => BodyKind::Static,
									BodyType::Kinematic => BodyKind::Kinematic,
									BodyType::Dynamic => BodyKind::Dynamic,
								},
								mass: *mass,
								linear_damping: *linear_damping,
								angular_damping: *angular_damping,
								gravity_scale: *gravity_scale,
								ccd: *use_ccd,
								..Default::default()
							};
							let _ = scene.world_mut().insert_one(entity, body);
						}
						Component::Collider {
							shape,
							friction,
							restitution,
							is_trigger,
						} => {
							let material = ColliderMaterial {
								friction: *friction,
								restitution: *restitution,
								..Default::default()
							};
							let world = scene.world_mut();
							let _ = match *shape {
								ColliderShape::Box { half_extents } => world.insert_one(entity, BoxCollider {
									half_extents: Vec3::from(half_extents),
									is_trigger: *is_trigger,
									material,
									..Default::default()
								}),
								ColliderShape::Sphere { radius } => world.insert_one(entity, SphereCollider {
									radius,
									is_trigger: *is_trigger,
									material,
									..Default::default()
								}),
								ColliderShape::Capsule { radius, height } => world.insert_one(entity, CapsuleCollider {
									radius,
									height,
									is_trigger: *is_trigger,
									material,
									..Default::default()
								}),
							};
						}
						Component::Joint {
							target_entity,
							local_anchor_a,
							local_anchor_b,
							kind,
						} => {
							let target = ids.get(*target_entity as usize).copied();
							insert_joint(scene.world_mut(), entity, target, Vec3::from(*local_anchor_a), Vec3::from(*local_anchor_b), *kind);
						}
						Component::ParticleEmitter(desc) => {
							let mut emitter = ParticleEmitter::new(particle_settings_from_desc(desc));
							if !desc.texture.is_empty() {
								match self.load_texture(&desc.texture, device, alloc, uploader, rendering) {
									Ok(id) => emitter.texture_id = Some(id),
									Err(err) => mochi_error!("Failed to load particle texture '{}': {err}", desc.texture),
								}
							}
							let _ = scene.world_mut().insert_one(entity, emitter);
						}
						Component::CharacterController(desc) => {
							let _ = scene.world_mut().insert_one(entity, character_controller_from_desc(desc));
						}
						Component::AudioSource(desc) => {
							let _ = scene.world_mut().insert_one(entity, audio_source_from_desc(desc));
						}
						Component::NavAgent(d) => {
							let _ = scene.world_mut().insert_one(entity, mochi_nav::NavAgent::from_desc(d));
						}
						Component::NavObstacle(shape) => {
							let shape = match *shape {
								mochi_files::mscene::NavObstacleShape::Box { half_extents } => mochi_nav::ObstacleShape::Box {
									half_extents: Vec3::new(half_extents[0], half_extents[1], half_extents[2]),
								},
								mochi_files::mscene::NavObstacleShape::Cylinder { radius, height } => {
									mochi_nav::ObstacleShape::Cylinder { radius, height }
								}
							};
							let _ = scene.world_mut().insert_one(entity, mochi_nav::NavObstacle::new(shape));
						}
						Component::NavLink(link) => {
							let _ = scene.world_mut().insert_one(entity, mochi_nav::OffMeshLink {
								end: Vec3::new(link.end[0], link.end[1], link.end[2]),
								radius: link.radius,
								bidirectional: link.bidirectional,
							});
						}
						Component::Animator { graph } if graph.is_empty() => {}
						Component::Animator { graph } => match self.load_anim_graph(graph) {
							Ok(g) => {
								let rig = scene
									.world()
									.get::<&AnimationPlayer>(entity)
									.ok()
									.map(|p| (Arc::clone(&p.rig), p.skin_index));
								if let Some((rig, skin)) = rig {
									let _ = scene.world_mut().insert_one(entity, Animator::new(g, rig, skin));
								}
							}
							Err(err) => mochi_error!("{err}"),
						},
						Component::AudioListener(desc) => {
							let _ = scene
								.world_mut()
								.insert_one(entity, AudioListener { active: desc.active });
						}
						Component::MeshRenderer { .. } => {}
					}
				}
			}

			spawned_map.push(spawned_entities);
		}

		// Wire Parent/Children hierarchy from EntityRecord::parent and compute initial GlobalTransformComponents
		for (idx, entity_rec) in entities.iter().enumerate() {
			if let Some(parent_idx) = entity_rec.parent
				&& let Some(parent_entity) = spawned_map.get(parent_idx as usize).and_then(|v| v.first().copied())
				&& let Some(&owner) = spawned_map.get(idx).and_then(|v| v.first())
			{
				scene.set_parent(owner, parent_entity);
			}
		}
		scene.propagate_transforms();

		spawned_map
	}
}


// Submesh

fn build_mesh_from_submesh(
	alloc: &dyn rhi::Allocator,
	uploader: &dyn rhi::Uploader,
	reader: &MAssetReader<'_>,
	sub: &SubmeshDesc,
) -> Arc<Mesh> {
	let vcount = sub.vertex_count as usize;
	let pos_bytes = reader.blob(sub.positions);
	let attr_bytes = reader.blob(sub.attributes);
	let uv1_bytes = sub.uv1.map(|s| reader.blob(s));
	let skin_bytes = sub.skin.map(|s| reader.blob(s));

	let mut vertices = Vec::with_capacity(vcount);
	let pos_stride = std::mem::size_of::<Position>();
	let attr_stride = std::mem::size_of::<VertexAttr>();
	let uv1_stride = std::mem::size_of::<VertexUv1>();
	let skin_stride = std::mem::size_of::<VertexSkin>();

	for i in 0..vcount {
		let p = read_position(&pos_bytes[i * pos_stride..(i + 1) * pos_stride]);
		let a = read_attr(&attr_bytes[i * attr_stride..(i + 1) * attr_stride]);
		let n = decode_oct_snorm16(a.normal_oct);
		let t = decode_oct_snorm16(a.tangent_oct);
		let uv1 = uv1_bytes
			.map(|b| read_uv1(&b[i * uv1_stride..(i + 1) * uv1_stride]).uv1)
			.unwrap_or([0.0, 0.0]);
		let (joints, weights) = skin_bytes
			.map(|b| {
				let s = read_skin(&b[i * skin_stride..(i + 1) * skin_stride]);
				(
					[s.joints[0] as u32, s.joints[1] as u32, s.joints[2] as u32, s.joints[3] as u32],
					[
						s.weights[0] as f32 / 255.0,
						s.weights[1] as f32 / 255.0,
						s.weights[2] as f32 / 255.0,
						s.weights[3] as f32 / 255.0,
					],
				)
			})
			.unwrap_or(([0, 0, 0, 0], [0.0, 0.0, 0.0, 0.0]));

		vertices.push(Vertex {
			pos: [p.pos[0], p.pos[1], p.pos[2], 1.0],
			normal: [n[0], n[1], n[2], 0.0],
			tangent: [t[0], t[1], t[2], 1.0],
			color: [
				a.color[0] as f32 / 255.0,
				a.color[1] as f32 / 255.0,
				a.color[2] as f32 / 255.0,
				a.color[3] as f32 / 255.0,
			],
			uv0: a.uv,
			uv1,
			joints,
			weights,
		});
	}

	let idx_bytes = reader.blob(sub.indices);
	let indices: Vec<u32> = match sub.index_format {
		IndexFormat::U16 => idx_bytes.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c) as u32).collect(),
		IndexFormat::U32 => idx_bytes.as_chunks::<4>().0.iter().map(|&c| u32::from_le_bytes(c)).collect(),
	};

	if indices.is_empty() {
		Mesh::new_unindexed_uploaded(alloc, uploader, &vertices)
	} else {
		Mesh::new_with_indices_uploaded(alloc, uploader, &vertices, &indices)
	}
}

fn read_position(b: &[u8]) -> Position {
	Position {
		pos: [
			f32::from_le_bytes(b[0..4].try_into().unwrap()),
			f32::from_le_bytes(b[4..8].try_into().unwrap()),
			f32::from_le_bytes(b[8..12].try_into().unwrap()),
		],
	}
}

fn read_attr(b: &[u8]) -> VertexAttr {
	VertexAttr {
		normal_oct: [
			i16::from_le_bytes(b[0..2].try_into().unwrap()),
			i16::from_le_bytes(b[2..4].try_into().unwrap()),
		],
		tangent_oct: [
			i16::from_le_bytes(b[4..6].try_into().unwrap()),
			i16::from_le_bytes(b[6..8].try_into().unwrap()),
		],
		uv: [
			f32::from_le_bytes(b[8..12].try_into().unwrap()),
			f32::from_le_bytes(b[12..16].try_into().unwrap()),
		],
		color: [b[16], b[17], b[18], b[19]],
	}
}

fn read_uv1(b: &[u8]) -> VertexUv1 {
	VertexUv1 {
		uv1: [
			f32::from_le_bytes(b[0..4].try_into().unwrap()),
			f32::from_le_bytes(b[4..8].try_into().unwrap()),
		],
	}
}

fn read_skin(b: &[u8]) -> VertexSkin {
	VertexSkin {
		joints: [
			u16::from_le_bytes(b[0..2].try_into().unwrap()),
			u16::from_le_bytes(b[2..4].try_into().unwrap()),
			u16::from_le_bytes(b[4..6].try_into().unwrap()),
			u16::from_le_bytes(b[6..8].try_into().unwrap()),
		],
		weights: [b[8], b[9], b[10], b[11]],
	}
}

fn decode_oct_snorm16(oct: [i16; 2]) -> [f32; 3] {
	let mut x = (oct[0] as f32 / 32767.0).clamp(-1.0, 1.0);
	let mut y = (oct[1] as f32 / 32767.0).clamp(-1.0, 1.0);
	let z = 1.0 - x.abs() - y.abs();
	if z < 0.0 {
		let old_x = x;
		x = (1.0 - y.abs()) * if old_x >= 0.0 { 1.0 } else { -1.0 };
		y = (1.0 - old_x.abs()) * if y >= 0.0 { 1.0 } else { -1.0 };
	}
	let len = (x * x + y * y + z * z).sqrt().max(1e-6);
	[x / len, y / len, z / len]
}

fn build_skeleton_rig(reader: &MAssetReader<'_>) -> Option<Arc<SkeletonRig>> {
	let meta = reader.meta();
	if meta.skins.is_empty() {
		return None;
	}

	let nodes: Vec<RigNode> = meta
		.nodes
		.iter()
		.map(|n| RigNode {
			name: n.name.clone(),
			parent: n.parent.map(|p| p as usize),
			translation: Vec3::new(n.translation[0], n.translation[1], n.translation[2]),
			rotation: Quat::new(n.rotation[0], n.rotation[1], n.rotation[2], n.rotation[3]).normalize(),
			scale: Vec3::new(n.scale[0], n.scale[1], n.scale[2]),
		})
		.collect();

	let skins: Vec<RigSkin> = meta
		.skins
		.iter()
		.map(|s| {
			let joint_node_indices: Vec<usize> = s.joint_node_indices.iter().map(|&idx| idx as usize).collect();
			let mut inverse_bind_matrices = Vec::with_capacity(joint_node_indices.len());
			let bytes = reader.blob(s.inverse_bind_matrices);
			for chunk in bytes.as_chunks::<48>().0 {
				let mut rows = [[0.0f32; 4]; 3];
				for (r, row) in rows.iter_mut().enumerate() {
					for (c, cell) in row.iter_mut().enumerate() {
						let off = (r * 4 + c) * 4;
						*cell = f32::from_le_bytes(chunk[off..off + 4].try_into().unwrap());
					}
				}
				inverse_bind_matrices.push(mat3x4_to_mat4x4(rows));
			}
			RigSkin {
				name: s.name.clone(),
				joint_node_indices,
				inverse_bind_matrices,
			}
		})
		.collect();

	let clips: Vec<AnimationClip> = meta
		.animations
		.iter()
		.map(|a| {
			let channels: Vec<AnimationChannel> = a
				.channels
				.iter()
				.map(|ch| {
					let ts_bytes = reader.blob(ch.timestamps);
					let val_bytes = reader.blob(ch.values);
					let timestamps: Vec<f32> = ts_bytes.as_chunks::<4>().0.iter().copied().map(f32::from_le_bytes).collect();
					let values: Vec<f32> = val_bytes.as_chunks::<4>().0.iter().copied().map(f32::from_le_bytes).collect();
					let path = match ch.path {
						AnimationPath::Translation => AnimChannelPath::Translation,
						AnimationPath::Rotation => AnimChannelPath::Rotation,
						AnimationPath::Scale => AnimChannelPath::Scale,
					};
					let interpolation = match ch.interpolation {
						AnimationInterpolation::Linear => AnimInterpolation::Linear,
						AnimationInterpolation::Step => AnimInterpolation::Step,
						AnimationInterpolation::CubicSpline => AnimInterpolation::CubicSpline,
					};
					AnimationChannel {
						node_index: ch.node_index as usize,
						path,
						interpolation,
						timestamps,
						values,
					}
				})
				.collect();
			AnimationClip {
				name: a.name.clone(),
				duration: a.duration,
				channels,
			}
		})
		.collect();

	Some(Arc::new(SkeletonRig::new(nodes, skins, clips)))
}


fn texture_format_to_rhi(format: TextureFormat) -> rhi::Format {
	match format {
		TextureFormat::Rgba8Unorm => rhi::Format::RGBA8_UNORM,
		TextureFormat::Rgba8Srgb => rhi::Format::RGBA8_SRGB,
		TextureFormat::Rg8Unorm => rhi::Format::V2Norm8U,
		TextureFormat::R8Unorm => rhi::Format::Norm8U,
		TextureFormat::Bc5Unorm => rhi::Format::Bc5Unorm,
		TextureFormat::Bc7Unorm => rhi::Format::Bc7Unorm,
		TextureFormat::Bc7Srgb => rhi::Format::Bc7Srgb,
		TextureFormat::Astc4x4Unorm => rhi::Format::Astc4x4Unorm,
		TextureFormat::Astc4x4Srgb => rhi::Format::Astc4x4Srgb,
		TextureFormat::Rgba16F => rhi::Format::V4Float16,
	}
}

fn texture_mip_slices<'a>(tex: &TextureDesc, data: &'a [u8]) -> Vec<&'a [u8]> {
	if tex.mip_offsets.is_empty() {
		return vec![data];
	}
	let mut mips = Vec::with_capacity(tex.mip_offsets.len());
	for i in 0..tex.mip_offsets.len() {
		let start = (tex.mip_offsets[i] as usize).min(data.len());
		let end = tex
			.mip_offsets
			.get(i + 1)
			.map(|&off| (off as usize).min(data.len()))
			.unwrap_or(data.len());
		if start < end {
			mips.push(&data[start..end]);
		}
	}
	mips
}

pub fn post_process_from_desc(pp: &mochi_files::mscene::PostProcessSettings) -> mochi_rendering::PostProcessSettings {
	mochi_rendering::PostProcessSettings {
		tonemapper: match pp.tonemapper {
			mochi_files::mscene::Tonemapper::Aces => mochi_rendering::Tonemapper::Aces,
			mochi_files::mscene::Tonemapper::Agx => mochi_rendering::Tonemapper::Agx,
			mochi_files::mscene::Tonemapper::Reinhard => mochi_rendering::Tonemapper::Reinhard,
			mochi_files::mscene::Tonemapper::Neutral => mochi_rendering::Tonemapper::Neutral,
			mochi_files::mscene::Tonemapper::None => mochi_rendering::Tonemapper::None,
		},
		exposure: pp.exposure,
		bloom_enabled: pp.bloom_enabled,
		bloom_threshold: pp.bloom_threshold,
		bloom_soft_knee: pp.bloom_soft_knee,
		bloom_intensity: pp.bloom_intensity,
		bloom_radius: pp.bloom_radius,
		contrast: pp.contrast,
		saturation: pp.saturation,
		temperature: pp.temperature,
		tint: pp.tint,
		vignette_intensity: pp.vignette_intensity,
		vignette_smoothness: pp.vignette_smoothness,
		ssao_enabled: pp.ssao_enabled,
		ssao_radius: pp.ssao_radius,
		ssao_bias: pp.ssao_bias,
		ssao_intensity: pp.ssao_intensity,
		auto_exposure_enabled: pp.auto_exposure_enabled,
		auto_exposure_min_ev: pp.auto_exposure_min_ev,
		auto_exposure_max_ev: pp.auto_exposure_max_ev,
		auto_exposure_speed_up: pp.auto_exposure_speed_up,
		auto_exposure_speed_down: pp.auto_exposure_speed_down,
		motion_blur_enabled: pp.motion_blur_enabled,
		motion_blur_intensity: pp.motion_blur_intensity,
		dof_enabled: pp.dof_enabled,
		dof_focus_distance: pp.dof_focus_distance,
		dof_aperture: pp.dof_aperture,
		dof_max_blur: pp.dof_max_blur,
		custom_stages: pp
			.custom_stages
			.iter()
			.map(|s| mochi_rendering::CustomPostProcessStage {
				name: s.name.clone(),
				shader_asset: s.shader_asset.clone(),
				injection: match s.injection {
					mochi_files::mscene::PostProcessInjection::BeforeTonemap => mochi_rendering::PostProcessInjection::BeforeTonemap,
					mochi_files::mscene::PostProcessInjection::AfterTonemap => mochi_rendering::PostProcessInjection::AfterTonemap,
				},
				enabled: s.enabled,
				params: s.params,
				spirv: None,
				dxil: None,
			})
			.collect(),
	}
}

pub fn fog_from_desc(f: &mochi_files::mscene::FogSettings) -> mochi_rendering::FogSettings {
	mochi_rendering::FogSettings {
		enabled: f.enabled,
		color: f.color,
		density: f.density,
		height_falloff: f.height_falloff,
		base_height: f.base_height,
		start_distance: f.start_distance,
		max_opacity: f.max_opacity,
		use_sky_color: f.use_sky_color,
		sun_scattering: f.sun_scattering,
	}
}

fn insert_joint(
	world: &mut mochi_ecs::World,
	entity: mochi_ecs::Entity,
	target: Option<EntityId>,
	anchor: Vec3<f32>,
	target_anchor: Vec3<f32>,
	kind: mochi_files::mscene::JointKind,
) {
	use mochi_files::mscene::JointKind as J;
	let _ = match kind {
		J::Spring { rest_length, stiffness, damping } => world.insert_one(entity, SpringJoint {
			target,
			anchor,
			target_anchor,
			rest_length,
			stiffness,
			damping,
		}),
		J::Distance { target_distance, stiffness, damping } => world.insert_one(entity, DistanceJoint {
			target,
			anchor,
			target_anchor,
			distance: target_distance,
			stiffness,
			damping,
		}),
		J::Fixed => world.insert_one(entity, FixedJoint { target, anchor, target_anchor }),
		J::Revolute { local_axis_a, local_axis_b, enable_limits, lower_angle_rad, upper_angle_rad } => world.insert_one(entity, HingeJoint {
			target,
			anchor,
			target_anchor,
			axis: Vec3::from(local_axis_a),
			target_axis: Vec3::from(local_axis_b),
			limits: enable_limits,
			lower_angle_deg: lower_angle_rad.to_degrees(),
			upper_angle_deg: upper_angle_rad.to_degrees(),
		}),
	};
}

pub fn character_controller_from_desc(d: &mochi_files::mscene::CharacterControllerDesc) -> CharacterController {
	CharacterController::new(d.height, d.radius, d.max_slope_deg, d.step_height, d.skin_width)
}

pub fn audio_source_from_desc(d: &mochi_files::mscene::AudioSourceDesc) -> AudioSource {
	use mochi_files::mscene::AudioAttenuation;
	AudioSource {
		clip: d.clip.clone(),
		bus: d.bus.clone(),
		volume: d.volume,
		pitch: d.pitch,
		looping: d.looping,
		autoplay: d.autoplay,
		spatial: d.spatial,
		attenuation: match d.attenuation {
			AudioAttenuation::None => Attenuation::None,
			AudioAttenuation::Linear => Attenuation::Linear,
			AudioAttenuation::Inverse => Attenuation::Inverse,
			AudioAttenuation::InverseSquare => Attenuation::InverseSquare,
		},
		min_distance: d.min_distance,
		max_distance: d.max_distance,
		doppler: d.doppler,
		stream: d.stream,
		..Default::default()
	}
}

pub fn particle_settings_from_desc(desc: &ParticleEmitterDesc) -> ParticleEmitterSettings {
	ParticleEmitterSettings {
		autoplay: desc.autoplay,
		looping: desc.looping,
		duration: desc.duration,
		max_particles: desc.max_particles,
		spawn_rate: desc.spawn_rate,
		burst_count: desc.burst_count,
		lifetime: desc.lifetime,
		speed: desc.speed,
		spread_angle_deg: desc.spread_angle_deg,
		emit_radius: desc.emit_radius,
		gravity_scale: desc.gravity_scale,
		drag: desc.drag,
		start_size: desc.start_size,
		end_size: desc.end_size,
		start_color: desc.start_color,
		end_color: desc.end_color,
		intensity: desc.intensity,
		blend_mode: match desc.blend_mode {
			ParticleBlendMode::Additive => mochi_rendering::ParticleBlendMode::Additive,
			ParticleBlendMode::AlphaBlend => mochi_rendering::ParticleBlendMode::AlphaBlend,
		},
		simulation_space: match desc.simulation_space {
			ParticleSimulationSpace::World => mochi_rendering::ParticleSimulationSpace::World,
			ParticleSimulationSpace::Local => mochi_rendering::ParticleSimulationSpace::Local,
		},
		soft_fade_distance: desc.soft_fade_distance,
		texture: desc.texture.clone(),
		seed: desc.seed,
	}
}
