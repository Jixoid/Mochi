// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::hash::{Hash, Hasher};
use std::sync::Arc;

use mochi_ecs::{Entity, InactiveInHierarchy, Scene, WorldTransform};
use mochi_except::*;
use mochi_material::SHADOW_BIAS;
use mochi_math::{Frustum, Mat4x4, Vec3};
use mochi_rhi::{
	self as rhi, AllocationCreate, AllocationLocation, BufferBuilder, BufferUsage, DepthStateBuilder, Format, PipelineGraphics, PipelineGraphicsBuilder,
	PipelineLayout, PipelineLayoutBuilder, PushConstantSlot, ShaderStage, TransferTime, UploadBufferBuilder, VT,
};

use crate::graph::GraphTexture;
use crate::shaders::{SPRITE_FRAG, SPRITE_SHADOW_FRAG, SPRITE_SHADOW_VERT, SPRITE_VERT};
use crate::{HDR_COLOR_FORMAT, LitSprite, LitSpriteTextures, Sprite, SpriteAnimatorState, SpriteFilter, SpriteTexture};


const NO_TEXTURE: u32 = u32::MAX;


#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq)]
struct GpuSprite {
	/// The bottom left corner in the world.
	origin: [f32; 4],
	/// From there to the bottom right and to the top left corner.
	right: [f32; 4],
	up: [f32; 4],
	/// Texture coordinates of the left, top, right and bottom side; swapped if the sprite is flipped.
	uv: [f32; 4],
	/// Where samples may lie, so that filtering does not reach the neighbors in an atlas: min, max.
	uv_bounds: [f32; 4],
	color: [f32; 4],
	texture_id: u32,
	nearest: u32,
	lit: u32,
	palette_size: u32,
	normal_id: u32,
	surface_id: u32,
	emissive_id: u32,
	palette_id: u32,
	/// The size of a pixel of the image in texture coordinates.
	texel: [f32; 2],
	volume: f32,
	tones: f32,
	roughness: f32,
	metallic: f32,
	emissive: f32,
	dither: f32,
}

const _: () = {
	assert!(std::mem::size_of::<GpuSprite>() == 160);
};


#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
struct SpritePushConstants {
	scene_address: u64,
	data_address: u64,
	depth_tex_id: u32,
	_pad: u32,
	inv_screen_size: [f32; 2],
}

unsafe impl rhi::NoUninit for SpritePushConstants {}

const _: () = {
	assert!(std::mem::size_of::<SpritePushConstants>() == 32);
};


#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct CasterPushConstants {
	view_proj: [f32; 16],
	data_address: u64,
	first: u32,
	_pad: u32,
}

unsafe impl rhi::NoUninit for CasterPushConstants {}

const _: () = {
	assert!(std::mem::size_of::<CasterPushConstants>() == 80);
};


/// Draw order: layer, order, distance from the camera's plane, and the entity so that ties do not flicker.
struct SortKey {
	layer: i32,
	order: i32,
	depth: f32,
	entity: Entity,
}

impl SortKey {
	fn compare(&self, other: &Self) -> std::cmp::Ordering {
		(self.layer, self.order)
			.cmp(&(other.layer, other.order))
			.then(other.depth.total_cmp(&self.depth))
			.then(self.entity.cmp(&other.entity))
	}
}


/// Draws the [`Sprite`]s of a scene over its lit image, in one draw call.
pub(crate) struct SpriteRenderer {
	_layout: Arc<dyn PipelineLayout>,
	pipeline: Arc<dyn PipelineGraphics>,
	_shadow_layout: Arc<dyn PipelineLayout>,
	shadow_pipeline: Arc<dyn PipelineGraphics>,
	buffers: [Option<Box<dyn rhi::Buffer>>; 2],
	capacities: [usize; 2],
	counts: [u32; 2],
	/// They follow the visible sprites in the buffer.
	caster_counts: [u32; 2],
	caster_signature: u64,
	sorted: Vec<(SortKey, GpuSprite)>,
	casters: Vec<GpuSprite>,
	items: Vec<GpuSprite>,
}

impl SpriteRenderer {
	pub(crate) fn new(pipemng: &dyn rhi::PipelineManager) -> Self {
		let layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Vertex | ShaderStage::Pixel,
			types: vec![VT::new(std::mem::size_of::<SpritePushConstants>() as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipemng)
		.expect("Failed to create sprite pipeline layout");
		let vert = SPRITE_VERT.build(pipemng).expect("Failed to create sprite vert shader");
		let frag = SPRITE_FRAG.build(pipemng).expect("Failed to create sprite frag shader");
		let pipeline = PipelineGraphicsBuilder::new(layout.as_ref(), vec![vert.as_ref(), frag.as_ref()])
			.topology(rhi::PrimitiveTopology::TriangleList)
			.color_targets(&[rhi::ColorTargetState::new(HDR_COLOR_FORMAT, rhi::BlendState::ALPHA_BLEND)])
			.build(pipemng)
			.expect("Failed to create sprite pipeline");

		let shadow_layout = PipelineLayoutBuilder::new(vec![PushConstantSlot {
			stage: ShaderStage::Vertex | ShaderStage::Pixel,
			types: vec![VT::new(std::mem::size_of::<CasterPushConstants>() as u64, 4, Format::Undefined, 1)],
		}])
		.build(pipemng)
		.expect("Failed to create sprite shadow pipeline layout");
		let vert = SPRITE_SHADOW_VERT.build(pipemng).expect("Failed to create sprite shadow vert shader");
		let frag = SPRITE_SHADOW_FRAG.build(pipemng).expect("Failed to create sprite shadow frag shader");
		let shadow_pipeline = PipelineGraphicsBuilder::new(shadow_layout.as_ref(), vec![vert.as_ref(), frag.as_ref()])
			.cull_mode(rhi::CullMode::None)
			.depth(DepthStateBuilder::new(Format::Depth32f, true).depth_clamp(true).bias(SHADOW_BIAS).build())
			.build(pipemng)
			.expect("Failed to create sprite shadow pipeline");

		Self {
			_layout: layout,
			pipeline,
			_shadow_layout: shadow_layout,
			shadow_pipeline,
			buffers: [None, None],
			capacities: [0; 2],
			counts: [0; 2],
			caster_counts: [0; 2],
			caster_signature: 0,
			sorted: Vec::new(),
			casters: Vec::new(),
			items: Vec::new(),
		}
	}

	pub(crate) fn upload(
		&mut self,
		alloc: &dyn rhi::Allocator,
		uploader: &dyn rhi::Uploader,
		frame: usize,
		scene: &Scene,
		view: &Mat4x4<f32>,
		frustum: &Frustum,
	) {
		collect(scene, view, frustum, &mut self.sorted, &mut self.casters);
		self.items.clear();
		self.items.extend(self.sorted.iter().map(|(_, sprite)| *sprite));
		self.counts[frame] = self.items.len() as u32;
		self.items.extend_from_slice(&self.casters);
		self.caster_counts[frame] = self.casters.len() as u32;
		self.caster_signature = signature(&self.casters);
		if self.items.is_empty() {
			return;
		}

		let buffer = &mut self.buffers[frame];
		if buffer.is_none() || self.capacities[frame] < self.items.len() {
			let capacity = self.items.len().max(64).next_power_of_two();
			*buffer = Some(
				BufferBuilder::new((capacity * std::mem::size_of::<GpuSprite>()) as u64)
					.usage(BufferUsage::StorageBuffer | BufferUsage::DeviceAddress)
					.create(AllocationCreate::Mapped)
					.location(AllocationLocation::Auto)
					.build(alloc),
			);
			self.capacities[frame] = capacity;
		}
		if let Some(buffer) = buffer {
			UploadBufferBuilder::new(buffer.as_mut(), bytes_of(&self.items)).time(TransferTime::Now).upload(uploader);
		}
	}

	/// Changes with the shadows that sprites cast. 0 if there are none.
	pub(crate) fn caster_signature(&self) -> u64 {
		self.caster_signature
	}

	/// Draws the sprites that cast shadows into the shadow map that is bound.
	pub(crate) fn record_casters(&self, pass: &mut dyn rhi::RecordGraphics, frame: usize, view_proj: [f32; 16]) {
		let count = self.caster_counts[frame];
		let Some(buffer) = self.buffers[frame].as_ref().filter(|_| count > 0) else { return };
		let pc = CasterPushConstants { view_proj, data_address: buffer.address(), first: self.counts[frame], _pad: 0 };
		pass.bind_pipeline(self.shadow_pipeline.as_ref());
		pass.push_constant(ShaderStage::Vertex | ShaderStage::Pixel, 0, &pc);
		pass.draw(count * 6, 1, 0, 0);
	}

	pub(crate) fn record(
		&self,
		cmd: &mut dyn rhi::Command,
		device: &dyn rhi::Device,
		frame: usize,
		color: &GraphTexture,
		depth_tex_id: u32,
		scene_address: u64,
	) {
		let (width, height) = (color.desc.width, color.desc.height);
		let count = self.counts[frame];
		if count == 0 || width == 0 || height == 0 {
			return;
		}
		let Some(buffer) = &self.buffers[frame] else { return };
		if color.desc.format != HDR_COLOR_FORMAT {
			mochi_warn!("SpriteRenderer: unexpected scene color format {:?}, skipping", color.desc.format);
			return;
		}
		let pc = SpritePushConstants {
			scene_address,
			data_address: buffer.address(),
			depth_tex_id,
			_pad: 0,
			inv_screen_size: [1.0 / width as f32, 1.0 / height as f32],
		};
		let target = color.render_target(device, None);
		cmd.record_graphics(target.as_ref(), |pass| {
			pass.set_viewport_and_scissor(width, height);
			pass.bind_pipeline(self.pipeline.as_ref());
			pass.push_constant(ShaderStage::Vertex | ShaderStage::Pixel, 0, &pc);
			pass.draw(count * 6, 1, 0, 0);
		});
	}
}

fn bytes_of(sprites: &[GpuSprite]) -> &[u8] {
	unsafe { std::slice::from_raw_parts(sprites.as_ptr() as *const u8, std::mem::size_of_val(sprites)) }
}

fn signature(casters: &[GpuSprite]) -> u64 {
	if casters.is_empty() {
		return 0;
	}
	let mut hasher = std::hash::DefaultHasher::new();
	for c in casters {
		// Not the light on them, which may change in every frame.
		(c.origin.map(f32::to_bits), c.right.map(f32::to_bits), c.up.map(f32::to_bits), c.uv.map(f32::to_bits)).hash(&mut hasher);
		(c.texture_id, c.color[3].to_bits()).hash(&mut hasher);
	}
	hasher.finish()
}

/// The visible sprites of `scene` in the order they are drawn, and those that cast shadows, also from off the screen.
fn collect(scene: &Scene, view: &Mat4x4<f32>, frustum: &Frustum, out: &mut Vec<(SortKey, GpuSprite)>, casters: &mut Vec<GpuSprite>) {
	out.clear();
	casters.clear();
	for (entity, (sprite, transform, texture, animator, lit, maps)) in scene
		.world()
		.query::<(&Sprite, &WorldTransform, Option<&SpriteTexture>, Option<&SpriteAnimatorState>, Option<&LitSprite>, Option<&LitSpriteTextures>)>()
		.without::<&InactiveInHierarchy>()
		.iter()
	{
		if !sprite.visible || sprite.color[3] <= 0.0 {
			continue;
		}
		let Some(mut gpu) = gpu_sprite(sprite, &transform.0, texture, animator.and_then(|a| a.region())) else { continue };
		if let Some(lit) = lit {
			gpu.set_light(lit, maps);
			if lit.cast_shadows {
				casters.push(gpu);
			}
		}
		let half = (vec3(gpu.right) + vec3(gpu.up)) * 0.5;
		let half_other = (vec3(gpu.right) - vec3(gpu.up)) * 0.5;
		let center = vec3(gpu.origin) + half;
		if !frustum.intersects_sphere(center, half.length().max(half_other.length())) {
			continue;
		}
		let key = SortKey {
			layer: sprite.layer,
			order: sprite.order,
			depth: -(*view * transform.translation()).z,
			entity,
		};
		out.push((key, gpu));
	}
	out.sort_unstable_by(|(a, _), (b, _)| a.compare(b));
}

impl GpuSprite {
	fn set_light(&mut self, lit: &LitSprite, maps: Option<&LitSpriteTextures>) {
		let id = |i: usize| maps.and_then(|m| m.ids[i]).unwrap_or(NO_TEXTURE);
		self.lit = 1;
		[self.normal_id, self.surface_id, self.emissive_id, self.palette_id] = std::array::from_fn(id);
		self.palette_size = maps.map_or(0, |m| m.palette_size);
		self.volume = if self.texture_id == NO_TEXTURE { 0.0 } else { lit.volume };
		self.tones = lit.tones as f32;
		self.roughness = lit.roughness;
		self.metallic = lit.metallic;
		self.emissive = lit.emissive;
		self.dither = lit.dither;
	}
}

fn vec3(v: [f32; 4]) -> Vec3<f32> {
	Vec3::new(v[0], v[1], v[2])
}

/// `None` while the image is not loaded. `frame` is the part of the image that an animator shows.
fn gpu_sprite(sprite: &Sprite, world: &Mat4x4<f32>, texture: Option<&SpriteTexture>, frame: Option<[f32; 4]>) -> Option<GpuSprite> {
	let (texture_id, width, height) = if sprite.texture.is_empty() && frame.is_none() {
		(NO_TEXTURE, 1.0, 1.0)
	} else {
		let texture = texture?;
		(texture.texture_id?, texture.width.max(1) as f32, texture.height.max(1) as f32)
	};
	let [x, y, w, h] = if texture_id == NO_TEXTURE { [0.0, 0.0, 1.0, 1.0] } else { frame.unwrap_or(sprite.pixels(width, height)) };
	let [size_x, size_y] = sprite.world_size(w, h);

	let axis = |column: fn(&mochi_math::Vec4<f32>) -> f32, length: f32| Vec3::new(column(&world.rows[0]), column(&world.rows[1]), column(&world.rows[2])) * length;
	let right = axis(|r| r.x, size_x);
	let up = axis(|r| r.y, size_y);
	let origin = axis(|r| r.w, 1.0) - right * sprite.pivot[0] - up * sprite.pivot[1];

	let (mut left_u, mut right_u) = (x / width, (x + w) / width);
	let (mut top_v, mut bottom_v) = (y / height, (y + h) / height);
	let uv_bounds = [left_u + 0.5 / width, top_v + 0.5 / height, right_u - 0.5 / width, bottom_v - 0.5 / height];
	if sprite.flip_x {
		std::mem::swap(&mut left_u, &mut right_u);
	}
	if sprite.flip_y {
		std::mem::swap(&mut top_v, &mut bottom_v);
	}
	Some(GpuSprite {
		origin: [origin.x, origin.y, origin.z, 1.0],
		right: [right.x, right.y, right.z, 0.0],
		up: [up.x, up.y, up.z, 0.0],
		uv: [left_u, top_v, right_u, bottom_v],
		uv_bounds,
		color: sprite.color,
		texture_id,
		nearest: u32::from(sprite.filter == SpriteFilter::Nearest),
		texel: [1.0 / width, 1.0 / height],
		..Default::default()
	})
}


#[cfg(test)]
mod tests {
	use mochi_ecs::LocalTransform;

	use super::*;
	use crate::Camera;

	fn texture(width: u32, height: u32) -> SpriteTexture {
		SpriteTexture { path: "a.png".into(), texture_id: Some(7), width, height }
	}

	#[test]
	fn size_follows_the_shown_part() {
		let sprite = Sprite { region: [16.0, 0.0, 16.0, 32.0], pivot: [0.5, 0.0], flip_x: true, ..Sprite::new("a.png") };
		let gpu = gpu_sprite(&sprite, &Mat4x4::IDENTITY, Some(&texture(64, 32)), None).unwrap();
		assert_eq!((gpu.right[0], gpu.up[1]), (1.0, 2.0));
		assert_eq!(gpu.origin, [-0.5, 0.0, 0.0, 1.0]);
		assert_eq!(gpu.uv, [0.5, 0.0, 0.25, 1.0]);
		assert!(gpu.uv_bounds[0] > 0.25 && gpu.uv_bounds[2] < 0.5);
		assert!(gpu_sprite(&sprite, &Mat4x4::IDENTITY, None, None).is_none());
		let frame = Some([0.0, 0.0, 16.0, 8.0]);
		let animated = gpu_sprite(&Sprite::default(), &Mat4x4::IDENTITY, Some(&texture(64, 32)), frame).unwrap();
		assert_eq!((animated.texture_id, animated.uv, animated.up[1]), (7, [0.0, 0.0, 0.25, 0.25], 0.5));
	}

	#[test]
	fn drawn_by_layer_order_and_distance() {
		let mut scene = Scene::new();
		let mut spawn = |id: f32, layer: i32, order: i32, z: f32, x: f32| {
			let sprite = Sprite { layer, order, color: [id, 0.0, 0.0, 1.0], ..Default::default() };
			scene.world_mut().spawn((LocalTransform::new(Vec3::new(x, 0.0, z)), sprite));
		};
		spawn(1.0, 1, -5, -9.0, 0.0);
		spawn(2.0, 0, 0, 1.0, 0.0);
		spawn(3.0, 0, 0, -1.0, 0.0);
		spawn(4.0, 0, 1, -2.0, 0.0);
		spawn(5.0, 0, 0, 0.0, 50.0);
		scene.propagate_transforms();

		let camera = Camera::orthographic(10.0, 0.1, 100.0);
		let tf = mochi_math::Transform::from_translation(Vec3::new(0.0, 0.0, 10.0));
		let view = camera.view_matrix(&tf);
		let frustum = Frustum::from_view_projection(&(camera.projection_matrix(1.0) * view));
		let (mut out, mut casters) = (Vec::new(), Vec::new());
		collect(&scene, &view, &frustum, &mut out, &mut casters);
		let ids: Vec<f32> = out.iter().map(|(_, s)| s.color[0]).collect();
		assert_eq!(ids, [3.0, 2.0, 4.0, 1.0], "the sprite off the screen is left out");
		assert!(casters.is_empty() && out.iter().all(|(_, s)| s.lit == 0));
	}

	#[test]
	fn shadows_are_cast_from_off_the_screen_and_redrawn_when_they_change() {
		let mut scene = Scene::new();
		let lit = LitSprite { cast_shadows: true, volume: 1.0, ..Default::default() };
		let entity = scene.world_mut().spawn((LocalTransform::new(Vec3::new(50.0, 0.0, 0.0)), Sprite::default(), lit));
		scene.propagate_transforms();
		let frustum = Frustum::from_view_projection(&Camera::orthographic(10.0, 0.1, 100.0).projection_matrix(1.0));
		let (mut out, mut casters) = (Vec::new(), Vec::new());
		let mut drawn = |scene: &Scene| {
			collect(scene, &Mat4x4::IDENTITY, &frustum, &mut out, &mut casters);
			assert!(out.is_empty());
			assert_eq!((casters.len(), casters[0].lit, casters[0].volume), (1, 1, 0.0), "a plain rectangle is flat");
			signature(&casters)
		};
		let first = drawn(&scene);
		scene.world().get::<&mut LitSprite>(entity).unwrap().emissive = 3.0;
		assert_eq!(drawn(&scene), first);
		scene.world().get::<&mut Sprite>(entity).unwrap().size = [2.0, 1.0];
		assert_ne!(drawn(&scene), first);
	}
}
