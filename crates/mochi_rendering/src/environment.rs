// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use mochi_rhi::{
	self as rhi, BlendState, ColorAttachmentBuilder, CompareOp, DepthStateBuilder, Format, Image2Builder, LoadOp, PipelineGraphics,
	PipelineGraphicsBuilder, PipelineLayout, PipelineLayoutBuilder, PushConstantSlot, RenderTargetBuilder, Sampler2Builder,
	SamplerAddressMode, SamplerFilter, SamplerMipmapMode, ShaderBuilder, ShaderStage, StoreOp, VT, View2Builder, View2Type,
};
use mochi_scene::{DirectionalLightComponent, Scene, SkyMode, SkySettings, TransformComponent};

use crate::HDR_COLOR_FORMAT;


static FULLSCREEN_VERT_SPV: &[u8] = include_bytes!("../../../res/shaders/fullscreen.vert.spv");
static BRDF_LUT_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/brdf_lut.frag.spv");
static SKY_PROCEDURAL_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/sky_procedural.frag.spv");
static EQUIRECT_TO_CUBE_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/equirect_to_cube.frag.spv");
static IBL_IRRADIANCE_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/ibl_irradiance.frag.spv");
static IBL_PREFILTER_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/ibl_prefilter.frag.spv");
static SKYBOX_FRAG_SPV: &[u8] = include_bytes!("../../../res/shaders/skybox.frag.spv");
static SKYBOX_VERT_SPV: &[u8] = include_bytes!("../../../res/shaders/skybox.vert.spv");

const BRDF_LUT_SIZE: u32 = 256;
const ENV_CUBE_SIZE: u32 = 256;
const IRRADIANCE_CUBE_SIZE: u32 = 32;
const PREFILTER_CUBE_SIZE: u32 = 128;
pub const PREFILTER_MIP_LEVELS: u32 = 5;


#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct SkyBakePushConstants {
	sun_dir_intensity: [f32; 4],
	sun_color_size: [f32; 4],
	ground_rayleigh: [f32; 4],
	mie_scale: f32,
	sky_intensity: f32,
	face_index: u32,
	_pad: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct EquirectToCubePushConstants {
	equirect_tex_id: u32,
	face_index: u32,
	sky_intensity: f32,
	_pad: f32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct IblIrradiancePushConstants {
	env_cubemap_id: u32,
	face_index: u32,
	_pad0: u32,
	_pad1: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct IblPrefilterPushConstants {
	env_cubemap_id: u32,
	face_index: u32,
	roughness: f32,
	_pad: f32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct SkyboxPushConstants {
	scene_address: u64,
	env_cubemap_id: u32,
	rotation_rad: f32,
}

unsafe impl rhi::NoUninit for SkyBakePushConstants {}
unsafe impl rhi::NoUninit for EquirectToCubePushConstants {}
unsafe impl rhi::NoUninit for IblIrradiancePushConstants {}
unsafe impl rhi::NoUninit for IblPrefilterPushConstants {}
unsafe impl rhi::NoUninit for SkyboxPushConstants {}

#[derive(Clone, PartialEq)]
struct BakeKey {
	mode: SkyMode,
	hdri_tex_id: Option<u32>,
	sun_dir: [i32; 3],
	sun_color: [i32; 3],
	sun_intensity: i32,
	sun_size_deg: i32,
	sky_intensity: i32,
	rayleigh_scale: i32,
	mie_scale: i32,
	ground_color: [i32; 3],
}

fn q(v: f32) -> i32 {
	(v * 1000.0).round() as i32
}

pub struct EnvironmentManager {
	_lut_sampler: Box<dyn rhi::Sampler2>,
	_cube_sampler: Box<dyn rhi::Sampler2>,
	_prefilter_sampler: Box<dyn rhi::Sampler2>,

	brdf_lut_image: Box<dyn rhi::Image2>,
	brdf_lut_view: Box<dyn rhi::View2>,
	pub brdf_lut_tex_id: u32,
	brdf_lut_baked: bool,

	env_image: Box<dyn rhi::Image2>,
	_env_cube_view: Box<dyn rhi::View2>,
	env_face_views: Vec<Box<dyn rhi::View2>>,
	pub env_cubemap_id: u32,

	irradiance_image: Box<dyn rhi::Image2>,
	_irradiance_cube_view: Box<dyn rhi::View2>,
	irradiance_face_views: Vec<Box<dyn rhi::View2>>,
	pub irradiance_cubemap_id: u32,

	prefilter_image: Box<dyn rhi::Image2>,
	_prefilter_cube_view: Box<dyn rhi::View2>,
	prefilter_mip_face_views: Vec<Vec<Box<dyn rhi::View2>>>,
	pub prefilter_cubemap_id: u32,

	_brdf_layout: Arc<dyn PipelineLayout>,
	brdf_pipeline: Arc<dyn PipelineGraphics>,

	_sky_proc_layout: Arc<dyn PipelineLayout>,
	sky_proc_pipeline: Arc<dyn PipelineGraphics>,

	_equirect_layout: Arc<dyn PipelineLayout>,
	equirect_pipeline: Arc<dyn PipelineGraphics>,

	_irradiance_layout: Arc<dyn PipelineLayout>,
	irradiance_pipeline: Arc<dyn PipelineGraphics>,

	_prefilter_layout: Arc<dyn PipelineLayout>,
	prefilter_pipeline: Arc<dyn PipelineGraphics>,

	skybox_layout: Arc<dyn PipelineLayout>,
	skybox_pipeline: Arc<dyn PipelineGraphics>,
	skybox_depth_format: Format,
	skybox_samples: rhi::MsaaSamples,

	hdri_equirect_tex_id: Option<u32>,
	last_bake_key: Option<BakeKey>,
}

impl EnvironmentManager {
	pub fn new(
		device: &dyn rhi::Device,
		alloc: &dyn rhi::Allocator,
		pipemng: &dyn rhi::PipelineManager,
		depth_format: Format,
		samples: rhi::MsaaSamples,
	) -> Self {
		let lut_sampler = Sampler2Builder::new([SamplerAddressMode::ClampToEdge; 3], SamplerFilter::Linear, SamplerFilter::Linear).build(alloc);
		let cube_sampler = Sampler2Builder::new([SamplerAddressMode::ClampToEdge; 3], SamplerFilter::Linear, SamplerFilter::Linear)
			.mipmap_mode(SamplerMipmapMode::Linear)
			.build(alloc);
		let prefilter_sampler = Sampler2Builder::new([SamplerAddressMode::ClampToEdge; 3], SamplerFilter::Linear, SamplerFilter::Linear)
			.mipmap_mode(SamplerMipmapMode::Linear)
			.lod_range(0.0, (PREFILTER_MIP_LEVELS - 1) as f32)
			.build(alloc);

		// BRDF LUT (256x256 RG16F)
		let brdf_lut_image = Image2Builder::new(BRDF_LUT_SIZE, BRDF_LUT_SIZE, Format::V2Float16)
			.usage(rhi::ImageUsage::ColorAttachment | rhi::ImageUsage::Sampled)
			.build(alloc);
		let brdf_lut_view = View2Builder::new(brdf_lut_image.as_ref(), Format::V2Float16).build(alloc);
		let brdf_lut_tex_id = device.write_texture_descriptor(brdf_lut_view.as_ref(), lut_sampler.as_ref());

		// Environment Cubemap (256x256x6 RGBA16F)
		let env_image = Image2Builder::new(ENV_CUBE_SIZE, ENV_CUBE_SIZE, HDR_COLOR_FORMAT)
			.cubemap()
			.usage(rhi::ImageUsage::ColorAttachment | rhi::ImageUsage::Sampled)
			.build(alloc);
		let env_cube_view = View2Builder::new(env_image.as_ref(), HDR_COLOR_FORMAT)
			.view_type(View2Type::Cube)
			.layer_range(0, Some(6))
			.build(alloc);
		let env_cubemap_id = device.write_cubemap_descriptor(env_cube_view.as_ref(), cube_sampler.as_ref());
		let env_face_views: Vec<_> = (0..6)
			.map(|face| {
				View2Builder::new(env_image.as_ref(), HDR_COLOR_FORMAT)
					.view_type(View2Type::D2)
					.mip_range(0, Some(1))
					.layer_range(face, Some(1))
					.build(alloc)
			})
			.collect();

		// Diffuse Irradiance Cubemap (32x32x6 RGBA16F)
		let irradiance_image = Image2Builder::new(IRRADIANCE_CUBE_SIZE, IRRADIANCE_CUBE_SIZE, HDR_COLOR_FORMAT)
			.cubemap()
			.usage(rhi::ImageUsage::ColorAttachment | rhi::ImageUsage::Sampled)
			.build(alloc);
		let irradiance_cube_view = View2Builder::new(irradiance_image.as_ref(), HDR_COLOR_FORMAT)
			.view_type(View2Type::Cube)
			.layer_range(0, Some(6))
			.build(alloc);
		let irradiance_cubemap_id = device.write_cubemap_descriptor(irradiance_cube_view.as_ref(), cube_sampler.as_ref());
		let irradiance_face_views: Vec<_> = (0..6)
			.map(|face| {
				View2Builder::new(irradiance_image.as_ref(), HDR_COLOR_FORMAT)
					.view_type(View2Type::D2)
					.mip_range(0, Some(1))
					.layer_range(face, Some(1))
					.build(alloc)
			})
			.collect();

		// Specular Prefilter Cubemap (128x128x6, 5 mip levels, RGBA16F)
		let prefilter_image = Image2Builder::new(PREFILTER_CUBE_SIZE, PREFILTER_CUBE_SIZE, HDR_COLOR_FORMAT)
			.cubemap()
			.mip_levels(PREFILTER_MIP_LEVELS)
			.usage(rhi::ImageUsage::ColorAttachment | rhi::ImageUsage::Sampled)
			.build(alloc);
		let prefilter_cube_view = View2Builder::new(prefilter_image.as_ref(), HDR_COLOR_FORMAT)
			.view_type(View2Type::Cube)
			.mip_range(0, Some(PREFILTER_MIP_LEVELS))
			.layer_range(0, Some(6))
			.build(alloc);
		let prefilter_cubemap_id = device.write_cubemap_descriptor(prefilter_cube_view.as_ref(), prefilter_sampler.as_ref());
		let prefilter_mip_face_views: Vec<Vec<_>> = (0..PREFILTER_MIP_LEVELS)
			.map(|mip| {
				(0..6)
					.map(|face| {
						View2Builder::new(prefilter_image.as_ref(), HDR_COLOR_FORMAT)
							.view_type(View2Type::D2)
							.mip_range(mip, Some(1))
							.layer_range(face, Some(1))
							.build(alloc)
					})
					.collect()
			})
			.collect();

		let fs_vert = ShaderBuilder::new(ShaderStage::Vertex, FULLSCREEN_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create environment fullscreen vert shader");

		// Pipelines
		let brdf_frag = ShaderBuilder::new(ShaderStage::Pixel, BRDF_LUT_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create BRDF LUT frag shader");
		let brdf_layout = PipelineLayoutBuilder::new(vec![])
			.build(pipemng)
			.expect("Failed to create BRDF LUT layout");
		let brdf_pipeline = PipelineGraphicsBuilder::new(brdf_layout.as_ref(), vec![fs_vert.as_ref(), brdf_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(Format::V2Float16, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create BRDF LUT pipeline");

		let sky_proc_frag = ShaderBuilder::new(ShaderStage::Pixel, SKY_PROCEDURAL_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create sky procedural frag shader");
		let sky_proc_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(std::mem::size_of::<SkyBakePushConstants>() as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipemng)
		.expect("Failed to create sky procedural layout");
		let sky_proc_pipeline = PipelineGraphicsBuilder::new(sky_proc_layout.as_ref(), vec![fs_vert.as_ref(), sky_proc_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(HDR_COLOR_FORMAT, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create sky procedural pipeline");

		let equirect_frag = ShaderBuilder::new(ShaderStage::Pixel, EQUIRECT_TO_CUBE_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create equirect-to-cube frag shader");
		let equirect_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<EquirectToCubePushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create equirect-to-cube layout");
		let equirect_pipeline = PipelineGraphicsBuilder::new(equirect_layout.as_ref(), vec![fs_vert.as_ref(), equirect_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(HDR_COLOR_FORMAT, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create equirect-to-cube pipeline");

		let irr_frag = ShaderBuilder::new(ShaderStage::Pixel, IBL_IRRADIANCE_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create IBL irradiance frag shader");
		let irradiance_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<IblIrradiancePushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create IBL irradiance layout");
		let irradiance_pipeline = PipelineGraphicsBuilder::new(irradiance_layout.as_ref(), vec![fs_vert.as_ref(), irr_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(HDR_COLOR_FORMAT, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create IBL irradiance pipeline");

		let pre_frag = ShaderBuilder::new(ShaderStage::Pixel, IBL_PREFILTER_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create IBL prefilter frag shader");
		let prefilter_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(
				std::mem::size_of::<IblPrefilterPushConstants>() as u64,
				4,
				Format::Undefined,
				1,
			)],
		}])
		.build(pipemng)
		.expect("Failed to create IBL prefilter layout");
		let prefilter_pipeline = PipelineGraphicsBuilder::new(prefilter_layout.as_ref(), vec![fs_vert.as_ref(), pre_frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(HDR_COLOR_FORMAT, BlendState::DISABLED)])
			.build(pipemng)
			.expect("Failed to create IBL prefilter pipeline");

		let skybox_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Pixel,
			types: vec![VT::new(std::mem::size_of::<SkyboxPushConstants>() as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipemng)
		.expect("Failed to create skybox layout");
		let skybox_pipeline = Self::build_skybox_pipeline(pipemng, skybox_layout.as_ref(), depth_format, samples);

		Self {
			_lut_sampler: lut_sampler,
			_cube_sampler: cube_sampler,
			_prefilter_sampler: prefilter_sampler,
			brdf_lut_image,
			brdf_lut_view,
			brdf_lut_tex_id,
			brdf_lut_baked: false,
			env_image,
			_env_cube_view: env_cube_view,
			env_face_views,
			env_cubemap_id,
			irradiance_image,
			_irradiance_cube_view: irradiance_cube_view,
			irradiance_face_views,
			irradiance_cubemap_id,
			prefilter_image,
			_prefilter_cube_view: prefilter_cube_view,
			prefilter_mip_face_views,
			prefilter_cubemap_id,
			_brdf_layout: brdf_layout,
			brdf_pipeline,
			_sky_proc_layout: sky_proc_layout,
			sky_proc_pipeline,
			_equirect_layout: equirect_layout,
			equirect_pipeline,
			_irradiance_layout: irradiance_layout,
			irradiance_pipeline,
			_prefilter_layout: prefilter_layout,
			prefilter_pipeline,
			skybox_layout,
			skybox_pipeline,
			skybox_depth_format: depth_format,
			skybox_samples: samples,
			hdri_equirect_tex_id: None,
			last_bake_key: None,
		}
	}

	fn build_skybox_pipeline(
		pipemng: &dyn rhi::PipelineManager,
		layout: &dyn PipelineLayout,
		depth_format: Format,
		samples: rhi::MsaaSamples,
	) -> Arc<dyn PipelineGraphics> {
		let vert = ShaderBuilder::new(ShaderStage::Vertex, SKYBOX_VERT_SPV, "main")
			.build(pipemng)
			.expect("Failed to create skybox vert shader");
		let frag = ShaderBuilder::new(ShaderStage::Pixel, SKYBOX_FRAG_SPV, "main")
			.build(pipemng)
			.expect("Failed to create skybox frag shader");
		let mut builder = PipelineGraphicsBuilder::new(layout, vec![vert.as_ref(), frag.as_ref()])
			.color_targets(&[rhi::ColorTargetState::new(HDR_COLOR_FORMAT, BlendState::DISABLED)])
			.samples(samples);
		if depth_format != Format::Undefined {
			builder = builder.depth(
				DepthStateBuilder::new(depth_format, false)
					.compare_op(CompareOp::LessOrEqual)
					.build(),
			);
		}
		builder.build(pipemng).expect("Failed to create skybox pipeline")
	}

	pub fn ensure_skybox_pipeline(&mut self, pipemng: &dyn rhi::PipelineManager, depth_format: Format, samples: rhi::MsaaSamples) {
		if self.skybox_depth_format == depth_format && self.skybox_samples == samples {
			return;
		}
		self.skybox_depth_format = depth_format;
		self.skybox_samples = samples;
		self.skybox_pipeline = Self::build_skybox_pipeline(pipemng, self.skybox_layout.as_ref(), depth_format, samples);
	}

	pub fn set_hdri_equirect_tex(&mut self, tex_id: Option<u32>) {
		if self.hdri_equirect_tex_id != tex_id {
			self.hdri_equirect_tex_id = tex_id;
			self.last_bake_key = None;
		}
	}

	/// Computes `(ibl_ids, ibl_params)` for `SceneFrameData`.
	pub fn ibl_gpu_data(&self, sky: &SkySettings) -> ([u32; 4], [f32; 4]) {
		let enabled = sky.mode != SkyMode::SolidColor && sky.ibl_intensity > 0.0;
		let ids = [
			self.irradiance_cubemap_id,
			self.prefilter_cubemap_id,
			self.brdf_lut_tex_id,
			u32::from(enabled),
		];
		let params = [
			sky.ibl_intensity.max(0.0),
			(PREFILTER_MIP_LEVELS - 1) as f32,
			sky.rotation_deg.to_radians(),
			0.0,
		];
		(ids, params)
	}

	fn resolve_sun(scene: &Scene, sky: &SkySettings) -> ([f32; 3], [f32; 3]) {
		if sky.sync_with_directional_light
			&& let Some((_e, (t, dl))) = scene
				.world()
				.query::<(&TransformComponent, &DirectionalLightComponent)>()
				.iter()
				.next()
		{
			let light_travel_dir = (t.rotation * dl.direction).normalize();
			// Direction TO the sun is opposite of light travel direction
			let to_sun = [-light_travel_dir.x, -light_travel_dir.y, -light_travel_dir.z];
			return (to_sun, [dl.color.x, dl.color.y, dl.color.z]);
		}

		let elev = sky.sun_elevation_deg.to_radians();
		let azim = sky.sun_azimuth_deg.to_radians();
		let cos_e = elev.cos();
		let dir = [cos_e * azim.sin(), elev.sin(), cos_e * azim.cos()];
		(dir, [1.0, 0.96, 0.90])
	}

	/// Bakes BRDF LUT (once) and Environment/Irradiance/Prefilter cubemaps whenever sky settings or sun change.
	pub fn bake_if_needed(&mut self, cmd: &mut dyn rhi::Command, device: &dyn rhi::Device, scene: &Scene) {
		// One-time BRDF LUT bake
		if !self.brdf_lut_baked {
			let lut_rt = RenderTargetBuilder::new(BRDF_LUT_SIZE, BRDF_LUT_SIZE)
				.colors(&[
					ColorAttachmentBuilder::new(self.brdf_lut_image.as_ref(), self.brdf_lut_view.as_ref(), Format::V2Float16)
						.load_op(LoadOp::Clear)
						.store_op(StoreOp::Store)
						.build(),
				])
				.build(device);
			cmd.record_graphics(lut_rt.as_ref(), |pass| {
				pass.set_viewport_and_scissor(BRDF_LUT_SIZE, BRDF_LUT_SIZE);
				pass.bind_pipeline(self.brdf_pipeline.as_ref());
				pass.draw(3, 1, 0, 0);
			});
			self.brdf_lut_baked = true;
		}

		let sky = scene.sky();
		if sky.mode == SkyMode::SolidColor {
			return;
		}

		let (sun_dir, sun_color) = Self::resolve_sun(scene, sky);
		let effective_mode = if sky.mode == SkyMode::Hdri && self.hdri_equirect_tex_id.is_some() {
			SkyMode::Hdri
		} else {
			SkyMode::Procedural
		};

		let key = BakeKey {
			mode: effective_mode,
			hdri_tex_id: if effective_mode == SkyMode::Hdri {
				self.hdri_equirect_tex_id
			} else {
				None
			},
			sun_dir: [q(sun_dir[0]), q(sun_dir[1]), q(sun_dir[2])],
			sun_color: [q(sun_color[0]), q(sun_color[1]), q(sun_color[2])],
			sun_intensity: q(sky.sun_intensity),
			sun_size_deg: q(sky.sun_size_deg),
			sky_intensity: q(sky.sky_intensity),
			rayleigh_scale: q(sky.rayleigh_scale),
			mie_scale: q(sky.mie_scale),
			ground_color: [q(sky.ground_color[0]), q(sky.ground_color[1]), q(sky.ground_color[2])],
		};

		if self.last_bake_key.as_ref() == Some(&key) {
			return;
		}

		// Bake 6 faces of Environment Cubemap
		let sun_cos_radius = (sky.sun_size_deg.clamp(0.1, 15.0) * 0.5).to_radians().cos();
		for (face, face_view) in self.env_face_views.iter().enumerate() {
			let rt = RenderTargetBuilder::new(ENV_CUBE_SIZE, ENV_CUBE_SIZE)
				.colors(&[
					ColorAttachmentBuilder::new(self.env_image.as_ref(), face_view.as_ref(), HDR_COLOR_FORMAT)
						.load_op(LoadOp::Clear)
						.store_op(StoreOp::Store)
						.build(),
				])
				.build(device);

			cmd.record_graphics(rt.as_ref(), |pass| {
				pass.set_viewport_and_scissor(ENV_CUBE_SIZE, ENV_CUBE_SIZE);
				if effective_mode == SkyMode::Hdri
					&& let Some(eq_id) = self.hdri_equirect_tex_id
				{
					pass.bind_pipeline(self.equirect_pipeline.as_ref());
					let pc = EquirectToCubePushConstants {
						equirect_tex_id: eq_id,
						face_index: face as u32,
						sky_intensity: sky.sky_intensity.max(0.0),
						_pad: 0.0,
					};
					pass.push_constant(ShaderStage::Pixel, 0, &pc);
				} else {
					pass.bind_pipeline(self.sky_proc_pipeline.as_ref());
					let pc = SkyBakePushConstants {
						sun_dir_intensity: [sun_dir[0], sun_dir[1], sun_dir[2], sky.sun_intensity.max(0.0)],
						sun_color_size: [sun_color[0], sun_color[1], sun_color[2], sun_cos_radius],
						ground_rayleigh: [
							sky.ground_color[0],
							sky.ground_color[1],
							sky.ground_color[2],
							sky.rayleigh_scale.max(0.05),
						],
						mie_scale: sky.mie_scale.max(0.0),
						sky_intensity: sky.sky_intensity.max(0.0),
						face_index: face as u32,
						_pad: 0,
					};
					pass.push_constant(ShaderStage::Pixel, 0, &pc);
				}
				pass.draw(3, 1, 0, 0);
			});
		}

		// Bake 6 faces of Diffuse Irradiance Cubemap
		for (face, face_view) in self.irradiance_face_views.iter().enumerate() {
			let rt = RenderTargetBuilder::new(IRRADIANCE_CUBE_SIZE, IRRADIANCE_CUBE_SIZE)
				.colors(&[
					ColorAttachmentBuilder::new(self.irradiance_image.as_ref(), face_view.as_ref(), HDR_COLOR_FORMAT)
						.load_op(LoadOp::Clear)
						.store_op(StoreOp::Store)
						.build(),
				])
				.build(device);

			cmd.record_graphics(rt.as_ref(), |pass| {
				pass.set_viewport_and_scissor(IRRADIANCE_CUBE_SIZE, IRRADIANCE_CUBE_SIZE);
				pass.bind_pipeline(self.irradiance_pipeline.as_ref());
				let pc = IblIrradiancePushConstants {
					env_cubemap_id: self.env_cubemap_id,
					face_index: face as u32,
					_pad0: 0,
					_pad1: 0,
				};
				pass.push_constant(ShaderStage::Pixel, 0, &pc);
				pass.draw(3, 1, 0, 0);
			});
		}

		// Bake 5 mip levels x 6 faces of Specular Prefilter Cubemap
		for (mip, face_views) in self.prefilter_mip_face_views.iter().enumerate() {
			let mip_size = (PREFILTER_CUBE_SIZE >> mip).max(1);
			let roughness = mip as f32 / (PREFILTER_MIP_LEVELS - 1) as f32;

			for (face, face_view) in face_views.iter().enumerate() {
				let rt = RenderTargetBuilder::new(mip_size, mip_size)
					.colors(&[
						ColorAttachmentBuilder::new(self.prefilter_image.as_ref(), face_view.as_ref(), HDR_COLOR_FORMAT)
							.load_op(LoadOp::Clear)
							.store_op(StoreOp::Store)
							.build(),
					])
					.build(device);

				cmd.record_graphics(rt.as_ref(), |pass| {
					pass.set_viewport_and_scissor(mip_size, mip_size);
					pass.bind_pipeline(self.prefilter_pipeline.as_ref());
					let pc = IblPrefilterPushConstants {
						env_cubemap_id: self.env_cubemap_id,
						face_index: face as u32,
						roughness,
						_pad: 0.0,
					};
					pass.push_constant(ShaderStage::Pixel, 0, &pc);
					pass.draw(3, 1, 0, 0);
				});
			}
		}

		self.last_bake_key = Some(key);
	}

	/// Records the Skybox draw inside the active HDR scene pass (depth LessOrEqual, z=1.0).
	pub fn record_skybox(&self, pass: &mut dyn rhi::RecordGraphics, width: u32, height: u32, scene_addr: u64, sky: &SkySettings) {
		if sky.mode == SkyMode::SolidColor {
			return;
		}
		pass.set_viewport_and_scissor(width, height);
		pass.bind_pipeline(self.skybox_pipeline.as_ref());

		let pc = SkyboxPushConstants {
			scene_address: scene_addr,
			env_cubemap_id: self.env_cubemap_id,
			rotation_rad: sky.rotation_deg.to_radians(),
		};
		pass.push_constant(ShaderStage::Pixel, 0, &pc);
		pass.draw(3, 1, 0, 0);
	}
}
