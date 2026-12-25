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
use mochi_files::asset_path::{cooked_path, navmesh_path_for_scene, split_label, view_name};
use mochi_files::document::{Document, DocumentKind, EntityDocument};
use mochi_files::mmaterial::{AlphaMode, Material};
use mochi_files::mpost::PostEffect;
use mochi_files::msprite::SpriteSheet;
use mochi_files::mtilemap::TilemapFile;
use mochi_files::mtimeline::Timeline;
use mochi_files::sdf::MeshSdf;
use mochi_files::mmesh::{AnimationInterpolation, AnimationPath, IndexFormat, MeshFile, Position, SubmeshDesc, VertexAttr, VertexSkin, VertexUv1};
use mochi_files::mshader::{ShaderCode, ShaderFile, ShaderStage};
use mochi_files::mtexture::{TextureFile, TextureFormat};
use mochi_files::prefab::{MAX_PREFAB_DEPTH, expand_instance, unknown_targets};
use mochi_files::primitive::{MeshSource, decode_oct_snorm16};
use mochi_material::{MaterialInstance, MaterialTemplate, PbrProperties};
use mochi_math::{Quat, Vec3, Vec4};
use mochi_rendering::{RenderingSystem, shaders};
use mochi_rhi as rhi;
use mochi_animation::{
	AnimChannelPath, AnimGraph, AnimInterpolation, AnimationChannel, AnimationClip, AnimationPlayer, Animator, AnimatorState, RigNode, RigSkin,
	Skeleton, SkeletonRig, TimelinePlayer, TimelineState, mat3x4_to_mat4x4,
};
use mochi_ecs::{Children, ComponentRegistry, Entity, EntityId, LocalTransform, Scene};
use mochi_rendering::{
	LitSprite, LitSpriteTextures, LoadedSpriteSheet, Mesh, MeshRenderer, Model, ModelState, ParticleEmitter, Sprite, SpriteAnimator, SpriteAnimatorState,
	SdfBuffer, SpriteTexture, Tilemap, TilemapState, SubmeshPart, Vertex};

use crate::source::{AssetError, AssetSource, DirSource, PakSource};


/// A mesh on the GPU: its submeshes, the material each slot uses by default and, for skinned meshes, the rig.
pub struct LoadedMesh {
	pub submeshes: Vec<LoadedSubmesh>,
	/// Cooked material path per slot; empty for the default material.
	pub slots: Vec<String>,
	pub rig: Option<Arc<SkeletonRig>>,
	pub joint_count: Option<usize>,
}

pub struct LoadedSubmesh {
	pub mesh: Arc<Mesh>,
	pub slot: usize,
	/// Index of the rig skin that deforms this submesh.
	pub skin: Option<usize>,
}


pub struct AssetManager {
	source: Arc<dyn AssetSource>,
	/// By cooked path; shapes by their description.
	meshes: HashMap<String, Arc<LoadedMesh>>,
	materials: HashMap<String, Arc<MaterialInstance>>,
	default_material: Option<Arc<MaterialInstance>>,
	default_surface_shader: Option<String>,
	/// GPU texture per (cooked path, sRGB view).
	textures: HashMap<(String, bool), u32>,
	shaders: std::sync::RwLock<HashMap<String, Arc<ShaderFile>>>,
	/// By cooked path.
	post_effects: HashMap<String, mochi_rendering::LoadedPostEffect>,
	anim_graphs: HashMap<String, Arc<AnimGraph>>,
	/// By cooked path.
	timelines: HashMap<String, Arc<Timeline>>,
	/// By cooked path.
	sprite_sheets: HashMap<String, Arc<LoadedSpriteSheet>>,
	prefabs: HashMap<String, Arc<Document>>,
	registry: ComponentRegistry,
	missing_hud_images: std::collections::HashSet<String>,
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
			source: source.into(),
			meshes: HashMap::new(),
			materials: HashMap::new(),
			default_material: None,
			default_surface_shader: None,
			textures: HashMap::new(),
			shaders: std::sync::RwLock::new(HashMap::new()),
			post_effects: HashMap::new(),
			anim_graphs: HashMap::new(),
			timelines: HashMap::new(),
			sprite_sheets: HashMap::new(),
			prefabs: HashMap::new(),
			registry: crate::engine_components(),
			missing_hud_images: std::collections::HashSet::new(),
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

	/// The source on its own, for what reads files by itself.
	pub fn share_source(&self) -> Arc<dyn AssetSource> {
		Arc::clone(&self.source)
	}

	pub fn read_bytes(&self, path: &str) -> Result<Vec<u8>, AssetError> {
		self.source.read(path)
	}

	pub fn clear_cache(&mut self) {
		self.meshes.clear();
		self.materials.clear();
		self.default_material = None;
		self.textures.clear();
		self.missing_hud_images.clear();
		self.anim_graphs.clear();
		self.timelines.clear();
		self.sprite_sheets.clear();
		self.prefabs.clear();
		self.hdri = None;
		self.post_effects.clear();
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

	/// Loads (and caches) a `.msprite` (a project path or its cooked path) and its image, whose size its frames need.
	fn load_sprite_sheet(
		&mut self,
		path: &str,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		rendering: &mut RenderingSystem,
	) -> Result<Arc<LoadedSpriteSheet>, AssetError> {
		let path = cooked_path(path);
		if let Some(sheet) = self.sprite_sheets.get(&path) {
			return Ok(Arc::clone(sheet));
		}
		let sheet = SpriteSheet::from_bytes(&self.source.read(&path)?)?;
		let id = self.load_texture(&sheet.texture, true, device, alloc, uploader, rendering)?;
		let (width, height) = rendering.texture_manager_mut().and_then(|t| t.size(id)).unwrap_or((1, 1));
		let sheet = LoadedSpriteSheet::new(sheet, width, height).map(Arc::new).map_err(|e| AssetError::Runtime(format!("sprite sheet '{path}': {e}")))?;
		self.sprite_sheets.insert(path, Arc::clone(&sheet));
		Ok(sheet)
	}

	fn load_tilemap(
		&mut self,
		path: &str,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		rendering: &mut RenderingSystem,
	) -> Result<(TilemapFile, Arc<LoadedSpriteSheet>), AssetError> {
		let map = TilemapFile::from_bytes(&self.source.read(&cooked_path(path))?)?;
		let sheet = self.load_sprite_sheet(&map.sheet, device, alloc, uploader, rendering)?;
		let [w, h] = sheet.sheet().grid.cell;
		map.check_tiles(sheet.tile_count(), w == h).map_err(AssetError::Runtime)?;
		Ok((map, sheet))
	}

	/// Loads (and caches) a `.mshader` (a project path or its cooked path; an entry point after a `#` is ignored).
	pub fn load_shader(&self, path: &str) -> Result<Arc<ShaderFile>, AssetError> {
		let path = cooked_path(split_label(path).0);
		if let Ok(cache) = self.shaders.read()
			&& let Some(code) = cache.get(&path)
		{
			return Ok(Arc::clone(code));
		}
		let code = Arc::new(ShaderFile::load(&self.source.read(&path)?)?);
		if let Ok(mut cache) = self.shaders.write() {
			cache.insert(path, Arc::clone(&code));
		}
		Ok(code)
	}

	/// Loads (and caches) a `.mpost` (a project path or its cooked path) with its shaders.
	pub fn load_post_effect(&mut self, path: &str) -> Result<mochi_rendering::LoadedPostEffect, AssetError> {
		let path = cooked_path(path);
		if let Some(e) = self.post_effects.get(&path) {
			return Ok(e.clone());
		}
		let effect = match shaders::engine_effect(&path) {
			Some(text) => ron::from_str(text).map_err(|e| AssetError::Runtime(format!("post effect '{path}': {e}")))?,
			None => PostEffect::from_bytes(&self.source.read(&path)?)?,
		};
		effect.validate().map_err(|e| AssetError::Runtime(format!("post effect '{path}': {e}")))?;
		let passes = effect.passes.iter().map(|p| self.load_pass_code(&p.shader)).collect::<Result<Vec<_>, _>>()?;
		let loaded = mochi_rendering::LoadedPostEffect(Arc::new(mochi_rendering::PostEffectCode { effect, passes }));
		self.post_effects.insert(path, loaded.clone());
		Ok(loaded)
	}

	/// A pass shader: an engine shader (`engine://shaders/...`) or a cooked project shader.
	fn load_pass_code(&self, path: &str) -> Result<mochi_rendering::PassCode, AssetError> {
		let entry = |code: &ShaderCode| {
			let entry = if code.is_empty() { Ok(None) } else { code.select(ShaderStage::Fragment, split_label(path).1) };
			entry.map(|e| e.cloned()).map_err(|e| AssetError::Runtime(format!("shader '{path}': {e}")))
		};
		let pass = if let Some(name) = shaders::engine_shader_name(path) {
			let code = |format| shaders::code(name, format).map_or(Ok(None), entry);
			mochi_rendering::PassCode { spirv: code(rhi::ShaderFormat::Spirv)?, dxil: code(rhi::ShaderFormat::Dxil)? }
		} else {
			let file = self.load_shader(path)?;
			mochi_rendering::PassCode { spirv: entry(&file.spirv)?, dxil: entry(&file.dxil)? }
		};
		if pass.spirv.is_none() && pass.dxil.is_none() {
			return Err(AssetError::Runtime(format!("shader '{path}' has no fragment entry point")));
		}
		Ok(pass)
	}

	/// Points the effect slots at their loaded code (after a reload: the new code).
	pub fn resolve_post_effects(&mut self, pp: &mut mochi_rendering::PostProcessSettings) {
		for slot in &mut pp.effects {
			if slot.effect.is_empty() {
				slot.loaded = None;
				continue;
			}
			let loaded = self.load_post_effect(&slot.effect).inspect_err(|err| mochi_warn!("Failed to load post effect '{}': {err}", slot.effect)).ok();
			if slot.loaded != loaded {
				slot.loaded = loaded;
			}
		}
	}

	/// Drops what is cached for the cooked file `path` and frees its GPU textures. The GPU must be idle and no scene
	/// may still use it.
	pub fn release(&mut self, path: &str, device: &dyn rhi::Device, rendering: &mut RenderingSystem) {
		if self.hdri.as_deref().map(cooked_path).as_deref() == Some(path) {
			self.hdri = None;
		}
		self.meshes.remove(path);
		self.materials.remove(path);
		self.post_effects.retain(|p, e| p != path && !e.0.effect.passes.iter().any(|pass| split_label(&pass.shader).0 == path));
		self.prefabs.remove(path);
		self.anim_graphs.remove(path);
		self.timelines.remove(path);
		self.sprite_sheets.retain(|p, s| p != path && s.texture() != path);
		// Materials hold the pipelines of their shaders.
		if self.shaders.write().is_ok_and(|mut cache| cache.remove(path).is_some()) {
			self.materials.clear();
			self.default_material = None;
		}
		let released: Vec<(String, bool)> = self.textures.keys().filter(|(p, _)| p == path).cloned().collect();
		if released.is_empty() {
			return;
		}
		// Materials hold the ids of the textures they use.
		self.materials.clear();
		for key in released {
			if let Some(id) = self.textures.remove(&key)
				&& let Some(tex_mng) = rendering.texture_manager_mut()
			{
				tex_mng.release(device, id);
			}
		}
	}

	pub fn release_all(&mut self, device: &dyn rhi::Device, rendering: &mut RenderingSystem) {
		if let Some(tex_mng) = rendering.texture_manager_mut() {
			for (_, id) in self.textures.drain() {
				tex_mng.release(device, id);
			}
		}
		self.clear_cache();
	}

	/// Cooked files with something cached.
	pub fn loaded_paths(&self) -> Vec<String> {
		let mut paths: Vec<String> = self
			.meshes
			.keys()
			.chain(self.materials.keys())
			.chain(self.prefabs.keys())
			.chain(self.post_effects.keys())
			.chain(self.sprite_sheets.keys())
			.chain(self.anim_graphs.keys())
			.chain(self.timelines.keys())
			.chain(self.textures.keys().map(|(p, _)| p))
			.filter(|p| !p.starts_with(SHAPE_KEY))
			.cloned()
			.collect();
		if let Ok(cache) = self.shaders.read() {
			paths.extend(cache.keys().cloned());
		}
		paths.sort_unstable();
		paths.dedup();
		paths
	}

	/// Loads a `.mtexture` (a project path or its cooked path) into the texture heap. `srgb` reads 8-bit color as
	/// sRGB, for color textures.
	pub fn load_texture(
		&mut self,
		path: &str,
		srgb: bool,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		rendering: &mut RenderingSystem,
	) -> Result<u32, AssetError> {
		if let Some(name) = view_name(path) {
			return Ok(rendering.view_texture(name, srgb));
		}
		let key = (cooked_path(path), srgb);
		if let Some(&id) = self.textures.get(&key) {
			return Ok(id);
		}
		let bytes = self.source.read(&key.0)?;
		let file = TextureFile::load(&bytes)?;
		let tex_mng = rendering
			.texture_manager_mut()
			.ok_or_else(|| AssetError::Runtime("TextureManager not initialized".into()))?;
		let format = texture_format_to_rhi(file.meta.format, srgb);
		let id = tex_mng.load_texture_mips(device, alloc, uploader, file.meta.width, file.meta.height, format, &file.mips());
		self.textures.insert(key, id);
		Ok(id)
	}

	/// The texture of an image that the HUD shows. Tells once about a file that can't be loaded.
	pub fn hud_texture(&mut self, path: &str, gpu: &rhi::GpuContext, rendering: &mut RenderingSystem) -> Option<u32> {
		if self.missing_hud_images.contains(path) {
			return None;
		}
		// The HUD is drawn in display values, so the file's are used as they are.
		self.load_texture(path, false, gpu.device.as_ref(), gpu.allocator.as_ref(), gpu.uploader.as_ref(), rendering)
			.inspect_err(|e| {
				mochi_error!("HUD image '{path}': {e}");
				self.missing_hud_images.insert(path.to_string());
			})
			.ok()
	}

	/// Loads a `.mmaterial` (a project path or its cooked path) with its textures and shader.
	pub fn load_material(
		&mut self,
		path: &str,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		rendering: &mut RenderingSystem,
	) -> Result<Arc<MaterialInstance>, AssetError> {
		let path = cooked_path(path);
		if let Some(m) = self.materials.get(&path) {
			return Ok(Arc::clone(m));
		}
		let material = Material::from_bytes(&self.source.read(&path)?)?;
		let instance = self.build_material(&material, device, alloc, uploader, rendering)?;
		self.materials.insert(path, Arc::clone(&instance));
		Ok(instance)
	}

	/// The shader of materials without their own (`RenderingConfig::default_surface_shader`); `None` is the engine's PBR.
	pub fn set_default_surface_shader(&mut self, shader: Option<String>) {
		self.default_surface_shader = shader.filter(|s| !s.is_empty());
		self.default_material = None;
		self.materials.clear();
	}

	/// The engine's default material, for slots without one.
	pub fn default_material(&mut self, rendering: &mut RenderingSystem) -> Result<Arc<MaterialInstance>, AssetError> {
		if let Some(m) = &self.default_material {
			return Ok(Arc::clone(m));
		}
		let template = rendering
			.default_template()
			.ok_or_else(|| AssetError::Runtime("default material template not available".into()))?;
		let template = match self.default_surface_shader.clone() {
			Some(shader) => self.surface_template(&shader, false, false, rendering).unwrap_or(template),
			None => template,
		};
		let m = MaterialInstance::new_default(template);
		self.default_material = Some(Arc::clone(&m));
		Ok(m)
	}

	fn build_material(
		&mut self,
		mat: &Material,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		rendering: &mut RenderingSystem,
	) -> Result<Arc<MaterialInstance>, AssetError> {
		let mut texture = |path: &Option<String>, srgb: bool| -> Option<u32> {
			let path = path.as_deref().filter(|p| !p.is_empty())?;
			self.load_texture(path, srgb, device, alloc, uploader, rendering)
				.inspect_err(|err| mochi_error!("Failed to load texture '{path}': {err}"))
				.ok()
		};
		let props = PbrProperties {
			base_color: Vec4::new_with(mat.base_color[0], mat.base_color[1], mat.base_color[2], mat.base_color[3]),
			roughness: mat.roughness,
			metallic: mat.metallic,
			emissive: Vec3::new(mat.emissive[0], mat.emissive[1], mat.emissive[2]),
			emissive_intensity: if mat.emissive != [0.0, 0.0, 0.0] { 1.0 } else { 0.0 },
			alpha_cutoff: if mat.alpha_mode == AlphaMode::Mask { mat.alpha_cutoff } else { 0.0 },
			albedo_texture_id: texture(&mat.base_color_texture, true),
			normal_texture_id: texture(&mat.normal_texture, false),
			orm_texture_id: texture(&mat.orm_texture, false),
			emissive_texture_id: texture(&mat.emissive_texture, true),
			..Default::default()
		};

		let is_transparent = mat.alpha_mode == AlphaMode::Blend || mat.base_color[3] < 0.999;
		let mut template = if mat.double_sided {
			rendering.get_or_create_custom_material_template(None, None, is_transparent, true).map_err(AssetError::Runtime)?
		} else {
			let template = if is_transparent { rendering.transparent_template() } else { rendering.default_template() };
			template.ok_or_else(|| AssetError::Runtime("material templates not available".into()))?
		};

		let shader = mat.shader.clone().filter(|s| !s.is_empty()).or_else(|| self.default_surface_shader.clone());
		if let Some(shader) = shader
			&& let Some(custom) = self.surface_template(&shader, is_transparent, mat.double_sided, rendering)
		{
			template = custom;
		}
		Ok(MaterialInstance::new(template, props, mat.params.clone(), mat.bounds_padding))
	}

	/// The template of a surface shader; `None` (with a warning) when it cannot be used.
	fn surface_template(
		&self,
		shader: &str,
		transparent: bool,
		double_sided: bool,
		rendering: &mut RenderingSystem,
	) -> Option<Arc<MaterialTemplate>> {
		let format = rendering.gpu().device.shader_format();
		let file = self.load_shader(shader).inspect_err(|err| mochi_warn!("Failed to load shader '{shader}': {err}")).ok()?;
		let code = match format {
			rhi::ShaderFormat::Spirv => &file.spirv,
			rhi::ShaderFormat::Dxil => &file.dxil,
		};
		if code.is_empty() {
			mochi_warn!("Shader '{shader}' has no bytecode for {format:?}");
			return None;
		}
		let names = split_label(shader).1;
		let template = code.select(ShaderStage::Vertex, names).and_then(|vert| match (vert, code.select(ShaderStage::Fragment, names)?) {
			(None, None) => Err("it has no `![vertex]` or `![fragment]` function".to_string()),
			(vert, frag) => rendering.get_or_create_custom_material_template(vert, frag, transparent, double_sided),
		});
		template.inspect_err(|err| mochi_warn!("Failed to build shader '{shader}': {err}")).ok()
	}

	/// Loads a `.mmesh` (a project path or its cooked path) onto the GPU.
	pub fn load_mesh(&mut self, path: &str, alloc: &dyn rhi::Allocator, uploader: &dyn rhi::Uploader) -> Result<Arc<LoadedMesh>, AssetError> {
		let path = cooked_path(path);
		if let Some(m) = self.meshes.get(&path) {
			return Ok(Arc::clone(m));
		}
		let bytes = self.source.read(&path)?;
		let file = MeshFile::load(&bytes)?;
		let meta = file.meta();
		let rig = build_skeleton_rig(&file);

		// A submesh is skinned by the skin of the node that draws it.
		let mut skins: Vec<Option<usize>> = vec![None; meta.submeshes.len()];
		if rig.is_some() {
			for node in &meta.nodes {
				if let Some(skin) = node.skin_index {
					for &sub in &node.submesh_indices {
						if let Some(slot) = skins.get_mut(sub as usize) {
							*slot = Some(skin as usize);
						}
					}
				}
			}
			for (index, sub) in meta.submeshes.iter().enumerate() {
				if sub.skin.is_some() && skins[index].is_none() {
					skins[index] = Some(0);
				}
			}
		}

		let loaded = Arc::new(LoadedMesh {
			submeshes: meta
				.submeshes
				.iter()
				.zip(skins)
				.map(|(sub, skin)| LoadedSubmesh {
					mesh: submesh_to_gpu(alloc, uploader, &file, sub),
					slot: sub.slot as usize,
					skin,
				})
				.collect(),
			slots: meta.slots.iter().map(|s| s.material.clone()).collect(),
			joint_count: meta.skins.first().map(|s| s.joint_node_indices.len()),
			rig,
		});
		self.meshes.insert(path, Arc::clone(&loaded));
		Ok(loaded)
	}

	/// The mesh of a `Model`'s source: a mesh file or a built shape. `None` for an empty asset path.
	pub fn load_mesh_source(
		&mut self,
		source: &MeshSource,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
	) -> Option<Result<Arc<LoadedMesh>, AssetError>> {
		if let MeshSource::Asset { path } = source {
			return (!path.is_empty()).then(|| self.load_mesh(path, alloc, uploader));
		}
		let key = format!("{SHAPE_KEY}{source:?}");
		if let Some(m) = self.meshes.get(&key) {
			return Some(Ok(Arc::clone(m)));
		}
		let data = source.shape_geometry()?;
		let loaded = Arc::new(LoadedMesh {
			submeshes: vec![LoadedSubmesh {
				mesh: gpu_mesh(alloc, uploader, &data.positions, &data.attributes, None, None, &data.indices, source.shape_sdf().as_ref()),
				slot: 0,
				skin: None,
			}],
			slots: vec![String::new()],
			rig: None,
			joint_count: None,
		});
		self.meshes.insert(key, Arc::clone(&loaded));
		Some(Ok(loaded))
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
		let path = &cooked_path(path);
		let doc = Document::from_bytes(DocumentKind::Scene, &self.source.read(path)?).map_err(|e| AssetError::Runtime(format!("'{path}': {e}")))?;
		let spawned = self.spawn_document(&doc, scene)?;
		self.warn_misplaced_settings(path, scene);
		self.resolve(device, alloc, uploader, rendering, scene);
		rendering.redraw_sub_viewports();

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

	/// Scenes cooked by `mochi compile` never trip this; it covers scenes written by other tools.
	fn warn_misplaced_settings(&self, path: &str, scene: &Scene) {
		let world = scene.world();
		let environments = world.query::<&mochi_ecs::Environment>().iter().count();
		if environments > 1 {
			mochi_warn!("'{path}' has {environments} Environment entities; scene settings are read from one of them");
		}
		for info in self.registry.iter().filter(|i| i.is_scene_setting()) {
			let stray = world.iter().filter(|e| info.has(world, e.entity()) && !e.has::<mochi_ecs::Environment>()).count();
			if stray > 0 {
				mochi_warn!("'{path}': {stray} {} component(s) outside the Environment entity are ignored", info.name());
			}
		}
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
			self.spawn_entity_at(entity, None, 0, scene, &mut spawned)?;
		}
		scene.propagate_transforms();
		Ok(spawned)
	}

	/// Spawns one document entity (a prefab instance is expanded) and its children under `parent`, without building
	/// runtime parts. Returns the entity made for `doc`.
	pub fn spawn_entity(&mut self, doc: &EntityDocument, parent: Option<Entity>, scene: &mut Scene) -> Result<Entity, AssetError> {
		self.spawn_entity_at(doc, parent, 0, scene, &mut Vec::new())
	}

	fn spawn_entity_at(
		&mut self,
		doc: &EntityDocument,
		parent: Option<Entity>,
		depth: usize,
		scene: &mut Scene,
		spawned: &mut Vec<Entity>,
	) -> Result<Entity, AssetError> {
		if let Some(path) = &doc.prefab {
			if depth >= MAX_PREFAB_DEPTH {
				return Err(AssetError::Runtime(format!("prefab '{path}' nests deeper than {MAX_PREFAB_DEPTH} levels")));
			}
			let instance_id = doc.id.unwrap_or_else(|| EntityId::new().raw());
			if let Ok(prefab) = self.load_prefab(path) {
				for target in unknown_targets(doc, &prefab) {
					mochi_warn!("Instance of '{path}': no entity {target} in the prefab");
				}
			}
			let expanded = expand_instance(doc, instance_id, |p| self.load_prefab(p).map_err(|e| e.to_string())).map_err(AssetError::Runtime)?;
			// The instance's own children come last; they are document entities, the prefab's are not.
			let own = doc.children.len();
			let inner = expanded.children.len() - own;
			let entity = self.spawn_plain(&expanded, parent, scene);
			spawned.push(entity);
			for (i, child) in expanded.children.iter().enumerate() {
				if i < inner {
					self.spawn_entity_at(child, Some(entity), depth + 1, scene, &mut Vec::new())?;
				} else {
					self.spawn_entity_at(child, Some(entity), depth, scene, spawned)?;
				}
			}
			return Ok(entity);
		}
		let entity = self.spawn_plain(doc, parent, scene);
		spawned.push(entity);
		for child in &doc.children {
			self.spawn_entity_at(child, Some(entity), depth, scene, spawned)?;
		}
		Ok(entity)
	}

	/// Spawns one entity with its components, without its children.
	fn spawn_plain(&self, doc: &EntityDocument, parent: Option<Entity>, scene: &mut Scene) -> Entity {
		let entity = scene.spawn((doc.id.map_or_else(EntityId::new, EntityId::from_raw),));
		if let Some(parent) = parent {
			scene.set_parent(entity, parent);
		}
		let world = scene.world_mut();
		for (name, value) in &doc.components {
			let Some(info) = self.registry.get(name) else {
				mochi_warn!("Unknown component '{name}' skipped");
				continue;
			};
			if let Err(e) = info.insert(world, entity, value) {
				mochi_error!("Component '{name}': {e}");
			}
		}
		entity
	}

	fn load_prefab(&mut self, path: &str) -> Result<Arc<Document>, AssetError> {
		let path = &cooked_path(path);
		if let Some(doc) = self.prefabs.get(path) {
			return Ok(Arc::clone(doc));
		}
		let doc = Document::from_bytes(DocumentKind::Prefab, &self.source.read(path)?).map_err(|e| AssetError::Runtime(format!("'{path}': {e}")))?;
		let doc = Arc::new(doc);
		self.prefabs.insert(path.to_string(), Arc::clone(&doc));
		Ok(doc)
	}

	/// Builds what components need at runtime and do not save: mesh renderers (and skeletons) for `Model`s, animator
	/// states for `Animator`s, particle and sprite textures, post effects and the sky's HDRI. Only does work for what is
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
			match self.load_texture(&texture, true, device, alloc, uploader, rendering) {
				Ok(id) => {
					if let Ok(mut e) = scene.world_mut().get::<&mut ParticleEmitter>(entity) {
						e.texture_id = Some(id);
					}
				}
				Err(err) => mochi_error!("Failed to load particle texture '{texture}': {err}"),
			}
		}

		self.resolve_sprites(device, alloc, uploader, rendering, scene);

		if !rendering.has_default_tonemap() {
			let tonemap = self.load_post_effect(mochi_rendering::ENGINE_TONEMAP);
			rendering.set_default_tonemap(tonemap.inspect_err(|e| mochi_error!("Engine tonemap effect: {e}")).ok());
		}
		// A scene without the setting gets its default effects (bloom and tonemapping) loaded.
		let mut pp = std::mem::take(mochi_ecs::environment_mut::<mochi_rendering::PostProcessSettings>(scene.world_mut()));
		self.resolve_post_effects(&mut pp);
		*mochi_ecs::environment_mut::<mochi_rendering::PostProcessSettings>(scene.world_mut()) = pp;

		let sky = mochi_ecs::environment::<mochi_rendering::SkySettings>(scene.world());
		let hdri = (sky.mode == mochi_rendering::SkyMode::Hdri && !sky.hdri_path.is_empty()).then_some(sky.hdri_path);
		if hdri != self.hdri {
			let tex = hdri.as_deref().and_then(|path| match self.load_texture(path, false, device, alloc, uploader, rendering) {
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

	/// Loads (and caches) a `.mtimeline` (a project path or its cooked path).
	fn load_timeline(&mut self, path: &str) -> Result<Arc<Timeline>, AssetError> {
		let path = cooked_path(path);
		if let Some(timeline) = self.timelines.get(&path) {
			return Ok(Arc::clone(timeline));
		}
		let timeline = Timeline::from_bytes(&self.source.read(&path)?)?;
		timeline.validate().map_err(|e| AssetError::Runtime(format!("timeline '{path}': {e}")))?;
		let timeline = Arc::new(timeline);
		self.timelines.insert(path, Arc::clone(&timeline));
		Ok(timeline)
	}

	/// Loads the timelines of new players and of those whose timeline has changed; those begin to play.
	pub fn resolve_timelines(&mut self, scene: &mut Scene) {
		let orphans: Vec<Entity> = scene.world().query::<&TimelineState>().without::<&TimelinePlayer>().iter().map(|(e, _)| e).collect();
		for entity in orphans {
			let _ = scene.world_mut().remove_one::<TimelineState>(entity);
		}
		let pending: Vec<(Entity, String, bool)> = scene
			.world()
			.query::<(&TimelinePlayer, Option<&TimelineState>)>()
			.iter()
			.filter(|(_, (player, state))| state.map_or(!player.timeline.is_empty(), |s| s.path() != player.timeline))
			.map(|(entity, (player, state))| (entity, player.timeline.clone(), player.autoplay || state.is_some()))
			.collect();
		for (entity, path, playing) in pending {
			let timeline = match path.is_empty() {
				true => None,
				false => self.load_timeline(&path).inspect_err(|err| mochi_error!("Failed to load timeline '{path}': {err}")).ok(),
			};
			let _ = scene.world_mut().insert_one(entity, TimelineState::new(path, timeline, playing));
		}
	}

	/// Loads the images of new sprites and of those whose image has changed. Scripts change them while the game runs, so
	/// the engine calls this before every frame.
	pub fn resolve_sprites(
		&mut self,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		rendering: &mut RenderingSystem,
		scene: &mut Scene,
	) {
		let orphans: Vec<Entity> = scene.world().query::<&SpriteAnimatorState>().without::<&SpriteAnimator>().iter().map(|(e, _)| e).collect();
		for entity in orphans {
			let _ = scene.world_mut().remove_one::<SpriteAnimatorState>(entity);
		}
		let pending: Vec<(Entity, String)> = scene
			.world()
			.query::<(&SpriteAnimator, Option<&SpriteAnimatorState>)>()
			.iter()
			.filter(|(_, (animator, state))| state.map_or(!animator.sheet.is_empty(), |s| s.path() != animator.sheet))
			.map(|(entity, (animator, _))| (entity, animator.sheet.clone()))
			.collect();
		for (entity, path) in pending {
			let sheet = if path.is_empty() {
				None
			} else {
				self.load_sprite_sheet(&path, device, alloc, uploader, rendering)
					.inspect_err(|err| mochi_error!("Failed to load sprite sheet '{path}': {err}"))
					.ok()
			};
			let _ = scene.world_mut().insert_one(entity, SpriteAnimatorState::new(path, sheet));
		}
		let orphans: Vec<Entity> = scene.world().query::<&TilemapState>().without::<&Tilemap>().iter().map(|(e, _)| e).collect();
		for entity in orphans {
			let _ = scene.world_mut().remove_one::<TilemapState>(entity);
		}
		let pending: Vec<(Entity, String)> = scene
			.world()
			.query::<(&Tilemap, Option<&TilemapState>)>()
			.iter()
			.filter(|(_, (tilemap, state))| state.map_or(!tilemap.map.is_empty(), |s| s.path() != tilemap.map))
			.map(|(entity, (tilemap, _))| (entity, tilemap.map.clone()))
			.collect();
		for (entity, path) in pending {
			let map = if path.is_empty() {
				None
			} else {
				self.load_tilemap(&path, device, alloc, uploader, rendering).inspect_err(|err| mochi_error!("Failed to load tilemap '{path}': {err}")).ok()
			};
			let _ = scene.world_mut().insert_one(entity, TilemapState::new(path, map));
		}
		// Also without a simulation, as in the editor.
		for (_, (animator, state)) in scene.world_mut().query_mut::<(&SpriteAnimator, &mut SpriteAnimatorState)>() {
			state.select(animator);
		}

		let pending: Vec<(Entity, String)> = scene
			.world()
			.query::<(&Sprite, Option<&SpriteAnimatorState>, Option<&TilemapState>, Option<&SpriteTexture>)>()
			.iter()
			.map(|(entity, (sprite, animator, tilemap, loaded))| {
				let sheet = tilemap.and_then(|t| t.sheet()).or(animator.and_then(|a| a.sheet()));
				(entity, sheet.map_or(&sprite.texture, |s| &s.sheet().texture), loaded)
			})
			.filter(|(_, texture, loaded)| !texture.is_empty() && loaded.is_none_or(|l| l.path != **texture))
			.map(|(entity, texture, _)| (entity, texture.to_string()))
			.collect();
		for (entity, path) in pending {
			let texture_id = self
				.load_texture(&path, true, device, alloc, uploader, rendering)
				.inspect_err(|err| mochi_error!("Failed to load sprite texture '{path}': {err}"))
				.ok();
			let size = texture_id.and_then(|id| rendering.texture_manager_mut()?.size(id));
			let (width, height) = size.unwrap_or((1, 1));
			let _ = scene.world_mut().insert_one(entity, SpriteTexture { path, texture_id, width, height });
		}

		let pending: Vec<(Entity, [(String, bool); 4])> = scene
			.world()
			.query::<(&LitSprite, Option<&SpriteAnimatorState>, Option<&TilemapState>, Option<&LitSpriteTextures>)>()
			.iter()
			.map(|(entity, (lit, animator, tilemap, loaded))| {
				let sheet = tilemap.and_then(|t| t.sheet()).or(animator.and_then(|a| a.sheet()));
				(entity, sheet.map_or_else(|| lit.images(), |s| s.images(lit)), loaded)
			})
			.filter(|(_, images, loaded)| {
				loaded.map_or(images.iter().any(|(path, _)| !path.is_empty()), |l| (0..4).any(|i| l.paths[i] != images[i].0))
			})
			.map(|(entity, images, _)| (entity, images.map(|(path, color)| (path.to_string(), color))))
			.collect();
		for (entity, images) in pending {
			let mut loaded = LitSpriteTextures::default();
			for (i, (path, color)) in images.into_iter().enumerate() {
				loaded.paths[i].clone_from(&path);
				if !path.is_empty() {
					loaded.ids[i] = self
						.load_texture(&path, color, device, alloc, uploader, rendering)
						.inspect_err(|err| mochi_error!("Failed to load sprite texture '{path}': {err}"))
						.ok();
				}
			}
			let size = loaded.ids[3].and_then(|id| rendering.texture_manager_mut()?.size(id));
			loaded.palette_size = size.map_or(0, |(width, _)| width);
			let _ = scene.world_mut().insert_one(entity, loaded);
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
				mesh: model.mesh.clone(),
				materials: model.materials.clone(),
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
			let loaded = match self.load_mesh_source(&model.mesh, alloc, uploader) {
				None => continue,
				Some(Ok(m)) => m,
				Some(Err(err)) => {
					mochi_error!("Failed to load mesh {:?}: {err}", model.mesh);
					continue;
				}
			};
			let materials: Vec<Arc<MaterialInstance>> = match (0..loaded.slots.len())
				.map(|slot| self.slot_material(&model, &loaded, slot, device, alloc, uploader, rendering))
				.collect()
			{
				Ok(m) => m,
				Err(err) => {
					mochi_error!("{err}");
					continue;
				}
			};

			for (index, sub) in loaded.submeshes.iter().enumerate() {
				let mut renderer = MeshRenderer::new(Arc::clone(&sub.mesh), Arc::clone(&materials[sub.slot]));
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
				if let (Some(rig), Some(skin)) = (&loaded.rig, sub.skin) {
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

	/// The material a model draws a mesh slot with: its override, else the mesh's own, else the default. A material
	/// that fails to load is reported and replaced by the default.
	#[allow(clippy::too_many_arguments)]
	fn slot_material(
		&mut self,
		model: &Model,
		mesh: &LoadedMesh,
		slot: usize,
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		rendering: &mut RenderingSystem,
	) -> Result<Arc<MaterialInstance>, AssetError> {
		let chosen = model.materials.get(slot).filter(|p| !p.is_empty()).or_else(|| mesh.slots.get(slot).filter(|p| !p.is_empty()));
		if let Some(path) = chosen {
			match self.load_material(path, device, alloc, uploader, rendering) {
				Ok(m) => return Ok(m),
				Err(err) => mochi_error!("Failed to load material '{path}': {err}"),
			}
		}
		self.default_material(rendering)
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
				match self.load_anim_graph(&cooked_path(&graph_path)) {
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



/// The graph an entity's animator states were built from.
struct AnimatorSource(String);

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


/// Key prefix of meshes built from shapes, which have no file.
const SHAPE_KEY: &str = "shape:";

fn submesh_to_gpu(alloc: &dyn rhi::Allocator, uploader: &dyn rhi::Uploader, file: &MeshFile<'_>, sub: &SubmeshDesc) -> Arc<Mesh> {
	fn read<T, const N: usize>(bytes: &[u8], decode: impl Fn([u8; N]) -> T) -> Vec<T> {
		bytes.as_chunks::<N>().0.iter().map(|&c| decode(c)).collect()
	}
	let f32_at = |b: &[u8], i: usize| f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
	let i16_at = |b: &[u8], i: usize| i16::from_le_bytes([b[i], b[i + 1]]);
	let u16_at = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]);

	let positions = read(file.blob(sub.positions), |b: [u8; 12]| Position {
		pos: [f32_at(&b, 0), f32_at(&b, 4), f32_at(&b, 8)],
	});
	let attributes = read(file.blob(sub.attributes), |b: [u8; 20]| VertexAttr {
		normal_oct: [i16_at(&b, 0), i16_at(&b, 2)],
		tangent_oct: [i16_at(&b, 4), i16_at(&b, 6)],
		uv: [f32_at(&b, 8), f32_at(&b, 12)],
		color: [b[16], b[17], b[18], b[19]],
	});
	let uv1 = sub.uv1.map(|s| read(file.blob(s), |b: [u8; 8]| VertexUv1 { uv1: [f32_at(&b, 0), f32_at(&b, 4)] }));
	let skin = sub.skin.map(|s| {
		read(file.blob(s), |b: [u8; 12]| VertexSkin {
			joints: [u16_at(&b, 0), u16_at(&b, 2), u16_at(&b, 4), u16_at(&b, 6)],
			weights: [b[8], b[9], b[10], b[11]],
		})
	});
	let index_bytes = file.blob(sub.indices);
	let indices: Vec<u32> = match sub.index_format {
		IndexFormat::U16 => read(index_bytes, |c: [u8; 2]| u16::from_le_bytes(c) as u32),
		IndexFormat::U32 => read(index_bytes, u32::from_le_bytes),
	};
	let count = sub.vertex_count as usize;
	if positions.len() < count || attributes.len() < count {
		mochi_error!("Submesh '{}' has fewer vertices than it declares", sub.name);
	}
	let sdf = sub.sdf.map(|(grid, data)| MeshSdf { grid, data: file.blob(data).to_vec() });
	gpu_mesh(alloc, uploader, &positions, &attributes, uv1.as_deref(), skin.as_deref(), &indices, sdf.as_ref())
}

#[allow(clippy::too_many_arguments)]
fn gpu_mesh(
	alloc: &dyn rhi::Allocator,
	uploader: &dyn rhi::Uploader,
	positions: &[Position],
	attributes: &[VertexAttr],
	uv1: Option<&[VertexUv1]>,
	skin: Option<&[VertexSkin]>,
	indices: &[u32],
	sdf: Option<&MeshSdf>,
) -> Arc<Mesh> {
	let vertices: Vec<Vertex> = positions
		.iter()
		.zip(attributes)
		.enumerate()
		.map(|(i, (p, a))| {
			let n = decode_oct_snorm16(a.normal_oct);
			let t = decode_oct_snorm16(a.tangent_oct);
			let (joints, weights) = skin.and_then(|s| s.get(i)).map_or(([0; 4], [0.0; 4]), |s| {
				(s.joints.map(u32::from), s.weights.map(|w| w as f32 / 255.0))
			});
			Vertex {
				pos: [p.pos[0], p.pos[1], p.pos[2], 1.0],
				normal: [n[0], n[1], n[2], 0.0],
				tangent: [t[0], t[1], t[2], 1.0],
				color: a.color.map(|c| c as f32 / 255.0),
				uv0: a.uv,
				uv1: uv1.and_then(|u| u.get(i)).map_or([0.0, 0.0], |u| u.uv1),
				joints,
				weights,
			}
		})
		.collect();
	if indices.is_empty() {
		Mesh::new_unindexed_uploaded(alloc, uploader, &vertices)
	} else {
		Mesh::new_with_indices_uploaded(alloc, uploader, &vertices, indices, sdf.map(|sdf| SdfBuffer::new(alloc, uploader, sdf)))
	}
}

fn build_skeleton_rig(reader: &MeshFile<'_>) -> Option<Arc<SkeletonRig>> {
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


fn texture_format_to_rhi(format: TextureFormat, srgb: bool) -> rhi::Format {
	match (format, srgb) {
		(TextureFormat::Rgba8, false) => rhi::Format::RGBA8_UNORM,
		(TextureFormat::Rgba8, true) => rhi::Format::RGBA8_SRGB,
		(TextureFormat::Rg8, _) => rhi::Format::V2Norm8U,
		(TextureFormat::R8, _) => rhi::Format::Norm8U,
		(TextureFormat::Bc5, _) => rhi::Format::Bc5Unorm,
		(TextureFormat::Bc7, false) => rhi::Format::Bc7Unorm,
		(TextureFormat::Bc7, true) => rhi::Format::Bc7Srgb,
		(TextureFormat::Astc4x4, false) => rhi::Format::Astc4x4Unorm,
		(TextureFormat::Astc4x4, true) => rhi::Format::Astc4x4Srgb,
		(TextureFormat::Rgba16F, _) => rhi::Format::V4Float16,
	}
}
