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
use mochi_files::document::{Document, DocumentKind, EntityDocument, cooked_path, navmesh_path_for_scene};
use mochi_material::{MaterialInstance, PbrProperties, TextureManager};
use mochi_math::{Quat, Vec3, Vec4};
use mochi_rendering::RenderingSystem;
use mochi_rhi as rhi;
use mochi_animation::{
	AnimChannelPath, AnimGraph, AnimInterpolation, AnimationChannel, AnimationClip, AnimationPlayer, Animator, AnimatorState, RigNode, RigSkin,
	Skeleton, SkeletonRig, mat3x4_to_mat4x4,
};
use mochi_ecs::{Children, ComponentRegistry, Entity, EntityId, LocalTransform, Scene};
use mochi_reflect::Value;
use mochi_rendering::{Mesh, MeshRenderer, Model, ModelState, ParticleEmitter, SubmeshPart, Vertex};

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
	prefabs: HashMap<String, Arc<Document>>,
	registry: ComponentRegistry,
	/// The HDRI currently bound as the sky.
	hdri: Option<String>,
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
			prefabs: HashMap::new(),
			registry: crate::engine_components(),
			hdri: None,
		}
	}

	/// The components scenes and prefabs can use.
	pub fn registry(&self) -> &ComponentRegistry {
		&self.registry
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
		self.prefabs.clear();
		self.hdri = None;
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
		if self.hdri.as_deref().map(cooked_path) == Some(path) {
			self.hdri = None;
		}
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

	/// Loads a cooked scene into `scene` (adding to what is there) with its navmesh, and builds the runtime parts of
	/// its components. Returns the spawned entities in document order (parents before children).
	pub fn load_scene(
		&mut self,
		path: &str,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		rendering: &mut RenderingSystem,
		scene: &mut Scene,
	) -> Result<Vec<Entity>, AssetError> {
		let path = cooked_path(path);
		let doc = Document::from_bytes(DocumentKind::Scene, &self.source.read(path)?).map_err(|e| AssetError::Runtime(format!("'{path}': {e}")))?;
		let spawned = self.spawn_document(&doc, scene)?;
		self.resolve(device, alloc, uploader, rendering, scene);

		mochi_nav::set_navmesh(scene, None);
		if mochi_nav::scene_nav_settings(&doc).is_some() {
			let nav_path = navmesh_path_for_scene(path);
			match self.source.read(&nav_path).map(|b| mochi_nav::NavMesh::from_bytes(&b)) {
				Ok(Ok(nav)) => mochi_nav::set_navmesh(scene, Some(nav)),
				Ok(Err(e)) => mochi_error!("Navmesh '{nav_path}': {e}"),
				Err(e) => mochi_warn!("Scene has navigation enabled but '{nav_path}' is missing ({e}); run `mochi compile`"),
			}
		}
		Ok(spawned)
	}

	/// Loads a cooked prefab and spawns it at `(position, rotation)`. Returns its root and every spawned entity.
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
	) -> Result<(Entity, Vec<Entity>), AssetError> {
		let instance = Document {
			entities: vec![EntityDocument {
				prefab: Some(path.to_string()),
				..Default::default()
			}],
		};
		let spawned = self.spawn_document(&instance, scene)?;
		let root = spawned[0];
		if let Ok(mut t) = scene.world_mut().get::<&mut LocalTransform>(root) {
			t.translation = position;
			t.rotation = rotation;
		}
		self.resolve(device, alloc, uploader, rendering, scene);
		let mut all = Vec::new();
		collect_subtree(scene.world(), root, &mut all);
		Ok((root, all))
	}

	/// Spawns the entities of a document, without building runtime parts (see [`AssetManager::resolve`]). Returns one
	/// entity per document entity in [`Document::flatten`] order; a prefab instance maps to the prefab's root.
	pub fn spawn_document(&mut self, doc: &Document, scene: &mut Scene) -> Result<Vec<Entity>, AssetError> {
		let mut spawned = Vec::new();
		for entity in &doc.entities {
			self.spawn_entity_at(entity, None, &HashMap::new(), 0, scene, &mut spawned)?;
		}
		scene.propagate_transforms();
		Ok(spawned)
	}

	/// Spawns one document entity (a prefab instance is expanded) and its children under `parent`, without building
	/// runtime parts. Returns the entity made for `doc`.
	pub fn spawn_entity(&mut self, doc: &EntityDocument, parent: Option<Entity>, scene: &mut Scene) -> Result<Entity, AssetError> {
		self.spawn_entity_at(doc, parent, &HashMap::new(), 0, scene, &mut Vec::new())
	}

	fn spawn_entity_at(
		&mut self,
		doc: &EntityDocument,
		parent: Option<Entity>,
		id_map: &HashMap<u64, u64>,
		depth: usize,
		scene: &mut Scene,
		spawned: &mut Vec<Entity>,
	) -> Result<Entity, AssetError> {
		let entity = match &doc.prefab {
			Some(path) => {
				if depth >= MAX_PREFAB_DEPTH {
					return Err(AssetError::Runtime(format!("prefab '{path}' nests deeper than {MAX_PREFAB_DEPTH} levels")));
				}
				let prefab = self.load_prefab(path)?;
				let root = prefab
					.entities
					.first()
					.ok_or_else(|| AssetError::Runtime(format!("prefab '{path}' has no entities")))?;
				// Every instance gets its own ids; references inside the prefab follow them.
				let mut ids = HashMap::new();
				for (_, e) in prefab.flatten() {
					if let Some(id) = e.id {
						ids.insert(id, EntityId::new().raw());
					}
				}
				if let (Some(instance_id), Some(root_id)) = (doc.id, root.id) {
					ids.insert(root_id, remap_id(instance_id, id_map));
				}
				let mut inner = Vec::new();
				let entity = self.spawn_entity_at(root, parent, &ids, depth + 1, scene, &mut inner)?;
				self.insert_components(entity, &doc.components, id_map, scene);
				entity
			}
			None => {
				let entity = scene.spawn((doc.id.map_or_else(EntityId::new, |id| EntityId::from_raw(remap_id(id, id_map))),));
				if let Some(parent) = parent {
					scene.set_parent(entity, parent);
				}
				self.insert_components(entity, &doc.components, id_map, scene);
				entity
			}
		};
		spawned.push(entity);
		for child in &doc.children {
			self.spawn_entity_at(child, Some(entity), id_map, depth, scene, spawned)?;
		}
		Ok(entity)
	}

	fn insert_components(&self, entity: Entity, components: &[(String, Value)], id_map: &HashMap<u64, u64>, scene: &mut Scene) {
		let world = scene.world_mut();
		for (name, value) in components {
			let Some(info) = self.registry.get(name) else {
				mochi_warn!("Unknown component '{name}' skipped");
				continue;
			};
			let remapped;
			let value = if id_map.is_empty() {
				value
			} else {
				remapped = remap_entities(value, id_map);
				&remapped
			};
			let result = if info.has(world, entity) {
				info.apply(world, entity, value)
			} else {
				info.insert(world, entity, value)
			};
			if let Err(e) = result {
				mochi_error!("Component '{name}': {e}");
			}
		}
	}

	fn load_prefab(&mut self, path: &str) -> Result<Arc<Document>, AssetError> {
		let path = cooked_path(path);
		if let Some(doc) = self.prefabs.get(path) {
			return Ok(Arc::clone(doc));
		}
		let doc = Document::from_bytes(DocumentKind::Prefab, &self.source.read(path)?).map_err(|e| AssetError::Runtime(format!("'{path}': {e}")))?;
		let doc = Arc::new(doc);
		self.prefabs.insert(path.to_string(), Arc::clone(&doc));
		Ok(doc)
	}

	/// Builds what components need at runtime and do not save: mesh renderers (and skeletons) for `Model`s, animator
	/// states for `Animator`s, particle textures, post-process shaders and the sky's HDRI. Only does work for what is
	/// new or changed, so it can run after every load or edit.
	pub fn resolve(
		&mut self,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		rendering: &mut RenderingSystem,
		scene: &mut Scene,
	) {
		self.resolve_models(device, alloc, uploader, rendering, scene);
		self.resolve_animators(scene);

		let pending: Vec<(Entity, String)> = scene
			.world()
			.query::<&ParticleEmitter>()
			.iter()
			.filter(|(_, e)| e.texture_id.is_none() && !e.settings.texture.is_empty())
			.map(|(entity, e)| (entity, e.settings.texture.clone()))
			.collect();
		for (entity, texture) in pending {
			match self.load_texture(cooked_path(&texture), device, alloc, uploader, rendering) {
				Ok(id) => {
					if let Ok(mut e) = scene.world_mut().get::<&mut ParticleEmitter>(entity) {
						e.texture_id = Some(id);
					}
				}
				Err(err) => mochi_error!("Failed to load particle texture '{texture}': {err}"),
			}
		}

		let pp_entities: Vec<Entity> = scene.world().query::<&mochi_rendering::PostProcessSettings>().iter().map(|(e, _)| e).collect();
		for entity in pp_entities {
			if let Ok(mut pp) = scene.world_mut().get::<&mut mochi_rendering::PostProcessSettings>(entity)
				&& pp.custom_stages.iter().any(|s| s.spirv.is_none() && s.dxil.is_none() && !s.shader_asset.is_empty())
			{
				self.resolve_post_process_shaders(&mut pp);
			}
		}

		let sky = mochi_ecs::environment::<mochi_rendering::SkySettings>(scene.world());
		let hdri = (sky.mode == mochi_rendering::SkyMode::Hdri && !sky.hdri_path.is_empty()).then_some(sky.hdri_path);
		if hdri != self.hdri {
			let tex = hdri.as_deref().and_then(|path| match self.load_hdri_texture(cooked_path(path), device, alloc, uploader, rendering) {
				Ok(id) => Some(id),
				Err(err) => {
					mochi_error!("Failed to load HDRI environment '{path}': {err}");
					None
				}
			});
			rendering.set_hdri_equirect_tex(tex);
			self.hdri = hdri;
		}
	}

	fn resolve_models(
		&mut self,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		rendering: &mut RenderingSystem,
		scene: &mut Scene,
	) {
		let models: Vec<(Entity, Model, Option<ModelState>)> = scene
			.world()
			.query::<(&Model, Option<&ModelState>)>()
			.iter()
			.map(|(e, (m, s))| (e, m.clone(), s.cloned()))
			.collect();

		for (entity, model, state) in models {
			let target = ModelState {
				asset: model.asset.clone(),
				material: model.material.clone(),
			};
			if state.as_ref() == Some(&target) {
				// Only the flags may have changed.
				for part in model_parts(scene.world(), entity) {
					if let Ok(mut r) = scene.world_mut().get::<&mut MeshRenderer>(part) {
						r.is_visible = model.visible;
						r.cast_shadows = model.cast_shadows;
						r.receive_shadows = model.receive_shadows;
					}
				}
				continue;
			}

			clear_model(scene, entity);
			let _ = scene.world_mut().insert_one(entity, target);
			if model.asset.is_empty() {
				continue;
			}
			let loaded = match self.load_model(cooked_path(&model.asset), device, alloc, uploader, rendering) {
				Ok(m) => m,
				Err(err) => {
					mochi_error!("Failed to load model '{}': {err}", model.asset);
					continue;
				}
			};
			let material = model.material.as_deref().and_then(|path| match self.load_material(cooked_path(path), device, alloc, uploader, rendering) {
				Ok(m) => Some(m),
				Err(err) => {
					mochi_error!("Failed to load material '{path}': {err}");
					None
				}
			});

			for (index, (mesh, own_material)) in loaded.submeshes.iter().enumerate() {
				let mut renderer = MeshRenderer::new(Arc::clone(mesh), Arc::clone(material.as_ref().unwrap_or(own_material)));
				renderer.is_visible = model.visible;
				renderer.cast_shadows = model.cast_shadows;
				renderer.receive_shadows = model.receive_shadows;

				// The first submesh is drawn by the entity itself, the others by hidden children.
				let part = if index == 0 {
					entity
				} else {
					let part = scene.spawn((LocalTransform::default(), SubmeshPart));
					scene.set_parent(part, entity);
					part
				};
				let world = scene.world_mut();
				let _ = world.insert_one(part, renderer);
				if let (Some(rig), Some(skin)) = (&loaded.rig, loaded.submesh_skins.get(index).copied().flatten()) {
					let joints = rig.skins.get(skin).map_or(0, |s| s.joint_node_indices.len());
					let mut skeleton = Skeleton::new(joints);
					let mut player = AnimationPlayer::new(Arc::clone(rig), skin);
					player.evaluate(0.0, &mut skeleton);
					let _ = world.insert(part, (skeleton, player));
				} else if let Some(joints) = loaded.joint_count {
					let _ = world.insert_one(part, Skeleton::new(joints));
				}
			}
		}
	}

	fn resolve_animators(&mut self, scene: &mut Scene) {
		let animators: Vec<(Entity, String)> = scene.world().query::<&Animator>().iter().map(|(e, a)| (e, a.graph.clone())).collect();
		for (entity, graph_path) in animators {
			// Rebuilding the model removes the source, so its new parts get animator states too.
			if scene.world().get::<&AnimatorSource>(entity).is_ok_and(|s| s.0 == graph_path) {
				continue;
			}
			let parts = model_parts(scene.world(), entity);
			let _ = scene.world_mut().insert_one(entity, AnimatorSource(graph_path.clone()));
			let graph = if graph_path.is_empty() {
				None
			} else {
				match self.load_anim_graph(cooked_path(&graph_path)) {
					Ok(g) => Some(g),
					Err(err) => {
						mochi_error!("{err}");
						None
					}
				}
			};
			for part in parts {
				let rig = scene.world().get::<&AnimationPlayer>(part).ok().map(|p| (Arc::clone(&p.rig), p.skin_index));
				let world = scene.world_mut();
				let _ = world.remove_one::<AnimatorState>(part);
				if let (Some(graph), Some((rig, skin))) = (&graph, rig) {
					let _ = world.insert_one(part, AnimatorState::new(Arc::clone(graph), rig, skin));
				}
			}
		}
	}
}


/// Prefabs instantiating prefabs deeper than this are rejected, which also catches a prefab that contains itself.
const MAX_PREFAB_DEPTH: usize = 16;

/// The graph an entity's animator states were built from.
struct AnimatorSource(String);

fn remap_id(id: u64, map: &HashMap<u64, u64>) -> u64 {
	map.get(&id).copied().unwrap_or(id)
}

fn remap_entities(value: &Value, map: &HashMap<u64, u64>) -> Value {
	let fields = |f: &[(String, Value)]| f.iter().map(|(n, v)| (n.clone(), remap_entities(v, map))).collect();
	match value {
		Value::Entity(id) => Value::Entity(remap_id(*id, map)),
		Value::List(items) => Value::List(items.iter().map(|v| remap_entities(v, map)).collect()),
		Value::Struct(f) => Value::Struct(fields(f)),
		Value::Variant(name, f) => Value::Variant(name.clone(), fields(f)),
		other => other.clone(),
	}
}

/// The entity and its submesh children: everything that draws its model.
fn model_parts(world: &mochi_ecs::World, entity: Entity) -> Vec<Entity> {
	let mut parts = vec![entity];
	if let Ok(children) = world.get::<&Children>(entity) {
		parts.extend(children.as_slice().iter().copied().filter(|&c| world.satisfies::<&SubmeshPart>(c).unwrap_or(false)));
	}
	parts
}

/// Removes what a model built, so it can be rebuilt from a changed `Model`.
fn clear_model(scene: &mut Scene, entity: Entity) {
	let parts = model_parts(scene.world(), entity);
	for &part in &parts[1..] {
		let _ = scene.despawn(part);
	}
	let world = scene.world_mut();
	let _ = world.remove_one::<MeshRenderer>(entity);
	let _ = world.remove_one::<Skeleton>(entity);
	let _ = world.remove_one::<AnimationPlayer>(entity);
	let _ = world.remove_one::<AnimatorState>(entity);
	let _ = world.remove_one::<ModelState>(entity);
	let _ = world.remove_one::<AnimatorSource>(entity);
}

fn collect_subtree(world: &mochi_ecs::World, root: Entity, out: &mut Vec<Entity>) {
	out.push(root);
	if let Ok(children) = world.get::<&Children>(root) {
		for &child in children.as_slice() {
			collect_subtree(world, child, out);
		}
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
