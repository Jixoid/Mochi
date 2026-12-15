// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::{MAGIC, MSCENE_MAGIC};


#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct Transform {
	pub translation: [f32; 3],
	pub rotation: [f32; 4],
	pub scale: [f32; 3],
}

impl Default for Transform {
	fn default() -> Self {
		Self {
			translation: [0.0, 0.0, 0.0],
			rotation: [0.0, 0.0, 0.0, 1.0],
			scale: [1.0, 1.0, 1.0],
		}
	}
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tonemapper {
	#[default]
	Aces,
	Agx,
	Reinhard,
	Neutral,
	None,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PostProcessInjection {
	#[default]
	BeforeTonemap,
	AfterTonemap,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct CustomPostProcessStageDesc {
	pub name: String,
	pub shader_asset: String,
	#[serde(default)]
	pub injection: PostProcessInjection,
	#[serde(default = "default_stage_enabled")]
	pub enabled: bool,
	#[serde(default)]
	pub params: [f32; 8],
}

fn default_stage_enabled() -> bool {
	true
}

impl Default for CustomPostProcessStageDesc {
	fn default() -> Self {
		Self {
			name: "Custom Stage".to_string(),
			shader_asset: String::new(),
			injection: PostProcessInjection::BeforeTonemap,
			enabled: true,
			params: [0.0; 8],
		}
	}
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct PostProcessSettings {
	pub tonemapper: Tonemapper,
	pub exposure: f32,
	pub bloom_enabled: bool,
	pub bloom_threshold: f32,
	pub bloom_soft_knee: f32,
	pub bloom_intensity: f32,
	pub bloom_radius: f32,
	pub contrast: f32,
	pub saturation: f32,
	pub temperature: f32,
	pub tint: f32,
	pub vignette_intensity: f32,
	pub vignette_smoothness: f32,
	pub ssao_enabled: bool,
	pub ssao_radius: f32,
	pub ssao_bias: f32,
	pub ssao_intensity: f32,
	pub auto_exposure_enabled: bool,
	pub auto_exposure_min_ev: f32,
	pub auto_exposure_max_ev: f32,
	pub auto_exposure_speed_up: f32,
	pub auto_exposure_speed_down: f32,
	pub motion_blur_enabled: bool,
	pub motion_blur_intensity: f32,
	#[serde(default)]
	pub dof_enabled: bool,
	#[serde(default = "default_dof_focus")]
	pub dof_focus_distance: f32,
	#[serde(default = "default_dof_aperture")]
	pub dof_aperture: f32,
	#[serde(default = "default_dof_max_blur")]
	pub dof_max_blur: f32,
	#[serde(default)]
	pub custom_stages: Vec<CustomPostProcessStageDesc>,
}

fn default_dof_focus() -> f32 {
	10.0
}

fn default_dof_aperture() -> f32 {
	0.15
}

fn default_dof_max_blur() -> f32 {
	8.0
}

impl Default for PostProcessSettings {
	fn default() -> Self {
		Self {
			tonemapper: Tonemapper::Aces,
			exposure: 1.0,
			bloom_enabled: true,
			bloom_threshold: 1.0,
			bloom_soft_knee: 0.5,
			bloom_intensity: 0.04,
			bloom_radius: 1.0,
			contrast: 1.0,
			saturation: 1.0,
			temperature: 0.0,
			tint: 0.0,
			vignette_intensity: 0.0,
			vignette_smoothness: 0.5,
			ssao_enabled: true,
			ssao_radius: 0.5,
			ssao_bias: 0.025,
			ssao_intensity: 1.2,
			auto_exposure_enabled: false,
			auto_exposure_min_ev: -4.0,
			auto_exposure_max_ev: 8.0,
			auto_exposure_speed_up: 3.0,
			auto_exposure_speed_down: 1.0,
			motion_blur_enabled: false,
			motion_blur_intensity: 0.5,
			dof_enabled: false,
			dof_focus_distance: 10.0,
			dof_aperture: 0.15,
			dof_max_blur: 8.0,
			custom_stages: Vec::new(),
		}
	}
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SkyMode {
	SolidColor,
	#[default]
	Procedural,
	Hdri,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SkySettings {
	pub mode: SkyMode,
	pub hdri_path: String,
	pub ibl_intensity: f32,
	pub sky_intensity: f32,
	pub rotation_deg: f32,
	pub sync_with_directional_light: bool,
	pub sun_elevation_deg: f32,
	pub sun_azimuth_deg: f32,
	pub sun_intensity: f32,
	pub sun_size_deg: f32,
	pub rayleigh_scale: f32,
	pub mie_scale: f32,
	pub ground_color: [f32; 3],
}

impl Default for SkySettings {
	fn default() -> Self {
		Self {
			mode: SkyMode::Procedural,
			hdri_path: String::new(),
			ibl_intensity: 1.0,
			sky_intensity: 1.0,
			rotation_deg: 0.0,
			sync_with_directional_light: true,
			sun_elevation_deg: 35.0,
			sun_azimuth_deg: 135.0,
			sun_intensity: 20.0,
			sun_size_deg: 1.5,
			rayleigh_scale: 1.0,
			mie_scale: 1.0,
			ground_color: [0.15, 0.14, 0.13],
		}
	}
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(default)]
pub struct FogSettings {
	pub enabled: bool,
	pub color: [f32; 3],
	pub density: f32,
	pub height_falloff: f32,
	pub base_height: f32,
	pub start_distance: f32,
	pub max_opacity: f32,
	pub use_sky_color: bool,
	pub sun_scattering: f32,
}

impl Default for FogSettings {
	fn default() -> Self {
		Self {
			enabled: false,
			color: [0.55, 0.62, 0.72],
			density: 0.02,
			height_falloff: 0.2,
			base_height: 0.0,
			start_distance: 0.0,
			max_opacity: 1.0,
			use_sky_color: false,
			sun_scattering: 0.5,
		}
	}
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SceneSettings {
	pub gravity: [f32; 3],
	pub ambient_color: [f32; 4],
	pub post_process: PostProcessSettings,
	pub sky: SkySettings,
	pub fog: FogSettings,
	/// Bake settings; `Some` means the scene has a navmesh (`<scene>.mnav` next to the cooked scene).
	#[serde(default)]
	pub navigation: Option<crate::mnav::NavSettings>,
}

impl Default for SceneSettings {
	fn default() -> Self {
		Self {
			gravity: [0.0, -9.81, 0.0],
			ambient_color: [0.03, 0.03, 0.03, 1.0],
			post_process: PostProcessSettings::default(),
			sky: SkySettings::default(),
			fog: FogSettings::default(),
			navigation: None,
		}
	}
}

/// Path of the baked navmesh that belongs to a cooked scene path.
pub fn navmesh_path_for_scene(scene_path: &str) -> String {
	let stem = scene_path
		.strip_suffix(".ron")
		.unwrap_or(scene_path)
		.strip_suffix(".mscene")
		.unwrap_or(scene_path);
	format!("{stem}.mnav")
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BodyType {
	Static,
	Kinematic,
	#[default]
	Dynamic,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum ColliderShape {
	Box { half_extents: [f32; 3] },
	Sphere { radius: f32 },
	Capsule { radius: f32, height: f32 },
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum JointKind {
	Spring {
		rest_length: f32,
		stiffness: f32,
		damping: f32,
	},
	Distance {
		target_distance: f32,
		stiffness: f32,
		damping: f32,
	},
	Fixed,
	Revolute {
		local_axis_a: [f32; 3],
		local_axis_b: [f32; 3],
		enable_limits: bool,
		lower_angle_rad: f32,
		upper_angle_rad: f32,
	},
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ParticleBlendMode {
	#[default]
	Additive,
	AlphaBlend,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ParticleSimulationSpace {
	#[default]
	World,
	Local,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ParticleEmitterDesc {
	pub autoplay: bool,
	pub looping: bool,
	pub duration: f32,
	pub max_particles: u32,
	pub spawn_rate: f32,
	pub burst_count: u32,
	pub lifetime: [f32; 2],
	pub speed: [f32; 2],
	pub spread_angle_deg: f32,
	pub emit_radius: f32,
	pub gravity_scale: f32,
	pub drag: f32,
	pub start_size: f32,
	pub end_size: f32,
	pub start_color: [f32; 4],
	pub end_color: [f32; 4],
	pub intensity: f32,
	pub blend_mode: ParticleBlendMode,
	pub simulation_space: ParticleSimulationSpace,
	pub soft_fade_distance: f32,
	pub texture: String,
	pub seed: u32,
}

impl Default for ParticleEmitterDesc {
	fn default() -> Self {
		Self {
			autoplay: true,
			looping: true,
			duration: 5.0,
			max_particles: 512,
			spawn_rate: 20.0,
			burst_count: 0,
			lifetime: [1.0, 2.0],
			speed: [1.0, 2.0],
			spread_angle_deg: 25.0,
			emit_radius: 0.0,
			gravity_scale: 0.0,
			drag: 0.0,
			start_size: 0.2,
			end_size: 0.05,
			start_color: [1.0, 1.0, 1.0, 1.0],
			end_color: [1.0, 1.0, 1.0, 0.0],
			intensity: 1.0,
			blend_mode: ParticleBlendMode::Additive,
			simulation_space: ParticleSimulationSpace::World,
			soft_fade_distance: 0.25,
			texture: String::new(),
			seed: 0,
		}
	}
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum Component {
	Camera {
		fov_deg: f32,
		near: f32,
		far: f32,
		is_active: bool,
		clear_color: [f32; 4],
	},
	DirectionalLight {
		color: [f32; 3],
		intensity: f32,
		direction: [f32; 3],
		cast_shadows: bool,
	},
	PointLight {
		color: [f32; 3],
		intensity: f32,
		radius: f32,
		#[serde(default)]
		cast_shadows: bool,
	},
	SpotLight {
		color: [f32; 3],
		intensity: f32,
		radius: f32,
		inner_cone_angle_deg: f32,
		outer_cone_angle_deg: f32,
		cast_shadows: bool,
	},
	MeshRenderer {
		/// `MSceneData::assets` indeksi
		asset_id: u32,
		is_visible: bool,
		cast_shadows: bool,
		#[serde(default)]
		material_override: Option<u32>,
	},
	Script {
		/// `MSceneData::scripts` indeksi
		script_id: u32,
		is_active: bool,
	},
	RigidBody {
		body_type: BodyType,
		mass: f32,
		linear_damping: f32,
		angular_damping: f32,
		gravity_scale: f32,
		use_ccd: bool,
	},
	Collider {
		shape: ColliderShape,
		friction: f32,
		restitution: f32,
		is_trigger: bool,
	},
	Joint {
		/// `MSceneData::entities` indeksi
		target_entity: u32,
		local_anchor_a: [f32; 3],
		local_anchor_b: [f32; 3],
		kind: JointKind,
	},
	ParticleEmitter(ParticleEmitterDesc),
	CharacterController(CharacterControllerDesc),
	AudioSource(AudioSourceDesc),
	AudioListener(AudioListenerDesc),
	/// Drives the entity's skinned meshes with a cooked `.manimgraph` (project-relative path).
	Animator { graph: String },
	NavAgent(NavAgentDesc),
	/// Carves its shape out of the navmesh at runtime; follows the entity (needs `runtime_rebuild`, enabled automatically).
	NavObstacle(NavObstacleShape),
	/// Off-mesh link from the entity's position to `end` (entity-local), baked into the navmesh.
	NavLink(NavLinkDesc),
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum NavObstacleShape {
	Box { half_extents: [f32; 3] },
	Cylinder { radius: f32, height: f32 },
}

impl Default for NavObstacleShape {
	fn default() -> Self {
		Self::Box {
			half_extents: [0.5, 0.5, 0.5],
		}
	}
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(default)]
pub struct NavLinkDesc {
	/// Link end point in the entity's local space; the start is the entity's position.
	pub end: [f32; 3],
	pub radius: f32,
	pub bidirectional: bool,
}

impl Default for NavLinkDesc {
	fn default() -> Self {
		Self {
			end: [0.0, 0.0, 2.0],
			radius: 0.5,
			bidirectional: true,
		}
	}
}

/// Crowd agent steered over the scene's navmesh.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(default)]
pub struct NavAgentDesc {
	pub radius: f32,
	pub height: f32,
	pub max_speed: f32,
	pub max_acceleration: f32,
	pub separation_weight: f32,
	/// 0 (cheap) to 3 (best).
	pub avoidance_quality: u8,
	pub stopping_distance: f32,
	pub face_movement: bool,
}

impl Default for NavAgentDesc {
	fn default() -> Self {
		Self {
			radius: 0.4,
			height: 1.8,
			max_speed: 3.5,
			max_acceleration: 8.0,
			separation_weight: 2.0,
			avoidance_quality: 3,
			stopping_distance: 0.2,
			face_movement: true,
		}
	}
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AudioAttenuation {
	None,
	Linear,
	#[default]
	Inverse,
	InverseSquare,
}

impl AudioAttenuation {
	pub const ALL: [Self; 4] = [Self::None, Self::Linear, Self::Inverse, Self::InverseSquare];

	pub fn name(self) -> &'static str {
		match self {
			Self::None => "None",
			Self::Linear => "Linear",
			Self::Inverse => "Inverse",
			Self::InverseSquare => "InverseSquare",
		}
	}
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct AudioSourceDesc {
	/// Project-relative audio file (`.wav`, `.ogg`, `.flac`, `.mp3`).
	pub clip: String,
	/// Target bus name; unknown names fall back to `Master`.
	pub bus: String,
	pub volume: f32,
	pub pitch: f32,
	pub looping: bool,
	pub autoplay: bool,
	pub spatial: bool,
	pub attenuation: AudioAttenuation,
	pub min_distance: f32,
	pub max_distance: f32,
	/// Doppler pitch-shift strength; 0 disables it.
	pub doppler: f32,
	/// Decode incrementally instead of loading the whole clip (long music/ambience).
	pub stream: bool,
}

impl Default for AudioSourceDesc {
	fn default() -> Self {
		Self {
			clip: String::new(),
			bus: "SFX".to_string(),
			volume: 1.0,
			pitch: 1.0,
			looping: false,
			autoplay: true,
			spatial: true,
			attenuation: AudioAttenuation::Inverse,
			min_distance: 1.0,
			max_distance: 50.0,
			doppler: 1.0,
			stream: false,
		}
	}
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(default)]
pub struct AudioListenerDesc {
	/// The first active listener wins; without one the active camera listens.
	pub active: bool,
}

impl Default for AudioListenerDesc {
	fn default() -> Self {
		Self { active: true }
	}
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(default)]
pub struct CharacterControllerDesc {
	pub height: f32,
	pub radius: f32,
	pub max_slope_deg: f32,
	pub step_height: f32,
	pub skin_width: f32,
}

impl Default for CharacterControllerDesc {
	fn default() -> Self {
		Self {
			height: 1.8,
			radius: 0.35,
			max_slope_deg: 45.0,
			step_height: 0.35,
			skin_width: 0.02,
		}
	}
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct EntityRecord {
	pub name: String,
	/// `MSceneData::entities` içindeki üst entity indeksi
	pub parent: Option<u32>,
	pub transform: Transform,
	pub components: Vec<Component>,
}


#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct MSceneData {
	pub name: String,
	pub settings: SceneSettings,
	/// Proje köküne göre `.masset` yolları
	pub assets: Vec<String>,
	/// Proje köküne göre `.qw` yolları
	pub scripts: Vec<String>,
	/// Hiyerarşisi `parent` indeksiyle düzleştirilmiş entity listesi
	pub entities: Vec<EntityRecord>,
}


const HEADER_SIZE: usize = 64;
const FORMAT_VERSION: u16 = 2;

pub fn is_current_format(header: &[u8]) -> bool {
	header.len() >= 34
		&& header[0..10] == MAGIC
		&& header[10..32] == MSCENE_MAGIC
		&& u16::from_le_bytes([header[32], header[33]]) == FORMAT_VERSION
}


pub struct MSceneWriter {
	data: MSceneData,
	asset_map: HashMap<String, u32>,
	script_map: HashMap<String, u32>,
}

impl MSceneWriter {
	pub fn new(name: impl Into<String>) -> Self {
		Self {
			data: MSceneData {
				name: name.into(),
				..Default::default()
			},
			asset_map: HashMap::new(),
			script_map: HashMap::new(),
		}
	}

	pub fn set_settings(&mut self, settings: SceneSettings) {
		self.data.settings = settings;
	}

	pub fn data(&self) -> &MSceneData {
		&self.data
	}

	pub fn intern_asset(&mut self, path: impl Into<String>) -> u32 {
		let path = path.into();
		if let Some(&id) = self.asset_map.get(&path) {
			return id;
		}
		let id = self.data.assets.len() as u32;
		self.asset_map.insert(path.clone(), id);
		self.data.assets.push(path);
		id
	}

	pub fn intern_script(&mut self, path: impl Into<String>) -> u32 {
		let path = path.into();
		if let Some(&id) = self.script_map.get(&path) {
			return id;
		}
		let id = self.data.scripts.len() as u32;
		self.script_map.insert(path.clone(), id);
		self.data.scripts.push(path);
		id
	}

	pub fn add_entity(&mut self, record: EntityRecord) -> u32 {
		let id = self.data.entities.len() as u32;
		self.data.entities.push(record);
		id
	}

	pub fn save(&self) -> Vec<u8> {
		const {
			assert!(MAGIC.len() + MSCENE_MAGIC.len() == 32);
		};

		let payload = postcard::to_stdvec(&self.data).expect("failed to serialize MSceneData");
		let data_offset = HEADER_SIZE as u64;

		let mut file = Vec::with_capacity(HEADER_SIZE + payload.len());

		// Header
		file.extend_from_slice(&MAGIC);
		file.extend_from_slice(&MSCENE_MAGIC);
		file.extend_from_slice(&FORMAT_VERSION.to_le_bytes()); // version
		file.extend_from_slice(&0u16.to_le_bytes()); // flags
		file.extend_from_slice(&0u32.to_le_bytes()); // reserved
		file.extend_from_slice(&data_offset.to_le_bytes());
		file.resize(HEADER_SIZE, 0);

		file.extend_from_slice(&payload);
		file
	}
}


pub struct MSceneReader {
	data: MSceneData,
}

impl MSceneReader {
	pub fn load(buffer: &[u8]) -> Result<Self, MSceneError> {
		if buffer.len() < HEADER_SIZE {
			return Err(MSceneError::CorruptedHeader);
		}

		if buffer[0..10] != MAGIC || buffer[10..32] != MSCENE_MAGIC {
			return Err(MSceneError::InvalidMagic);
		}

		let version = u16::from_le_bytes([buffer[32], buffer[33]]);
		if version != FORMAT_VERSION {
			return Err(MSceneError::UnsupportedVersion(version));
		}

		let data_offset_u64 = u64::from_le_bytes(buffer[40..48].try_into().map_err(|_| MSceneError::CorruptedHeader)?);
		let data_offset = usize::try_from(data_offset_u64).map_err(|_| MSceneError::OutOfBounds)?;
		if data_offset < HEADER_SIZE || data_offset > buffer.len() {
			return Err(MSceneError::OutOfBounds);
		}

		let data: MSceneData = postcard::from_bytes(&buffer[data_offset..]).map_err(|_| MSceneError::CorruptedData)?;

		let entity_count = data.entities.len() as u32;
		let asset_count = data.assets.len() as u32;
		let script_count = data.scripts.len() as u32;

		for (idx, entity) in data.entities.iter().enumerate() {
			if let Some(parent) = entity.parent
				&& (parent >= entity_count || parent == idx as u32)
			{
				return Err(MSceneError::InvalidReference);
			}
			for comp in &entity.components {
				match *comp {
					Component::MeshRenderer {
						asset_id,
						material_override,
						..
					} if asset_id >= asset_count || material_override.is_some_and(|m| m >= asset_count) => {
						return Err(MSceneError::InvalidReference);
					}
					Component::Script { script_id, .. } if script_id >= script_count => {
						return Err(MSceneError::InvalidReference);
					}
					Component::Joint { target_entity, .. } if target_entity >= entity_count => {
						return Err(MSceneError::InvalidReference);
					}
					_ => {}
				}
			}
		}

		Ok(Self { data })
	}

	pub fn data(&self) -> &MSceneData {
		&self.data
	}

	pub fn asset_path(&self, id: u32) -> Option<&str> {
		self.data.assets.get(id as usize).map(String::as_str)
	}

	pub fn script_path(&self, id: u32) -> Option<&str> {
		self.data.scripts.get(id as usize).map(String::as_str)
	}
}


#[derive(Debug)]
pub enum MSceneError {
	InvalidMagic,
	UnsupportedVersion(u16),
	CorruptedHeader,
	CorruptedData,
	OutOfBounds,
	InvalidReference,
}

impl std::fmt::Display for MSceneError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::InvalidMagic => f.write_str("invalid mscene magic"),
			Self::UnsupportedVersion(v) => write!(f, "unsupported mscene version: {v}"),
			Self::CorruptedHeader => f.write_str("corrupted mscene header"),
			Self::CorruptedData => f.write_str("corrupted mscene data"),
			Self::OutOfBounds => f.write_str("mscene data out of bounds"),
			Self::InvalidReference => f.write_str("mscene contains out-of-range entity/asset/script index"),
		}
	}
}

impl std::error::Error for MSceneError {}
