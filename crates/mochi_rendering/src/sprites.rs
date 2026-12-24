// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use mochi_ecs::{Entity, InactiveInHierarchy, Scene, WorldTransform};
use mochi_except::*;
use mochi_math::{Frustum, Mat4x4, Vec3};
use mochi_rhi::{
	self as rhi, AllocationCreate, AllocationLocation, BufferBuilder, BufferUsage, Format, PipelineGraphics, PipelineGraphicsBuilder,
	PipelineLayout, PipelineLayoutBuilder, PushConstantSlot, ShaderStage, TransferTime, UploadBufferBuilder, VT,
};

use crate::graph::GraphTexture;
use crate::shaders::{SPRITE_FRAG, SPRITE_VERT};
use crate::{HDR_COLOR_FORMAT, Sprite, SpriteFilter, SpriteTexture};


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
	_pad: [u32; 2],
}

const _: () = {
	assert!(std::mem::size_of::<GpuSprite>() == 112);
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
	buffers: [Option<Box<dyn rhi::Buffer>>; 2],
	capacities: [usize; 2],
	counts: [u32; 2],
	sorted: Vec<(SortKey, GpuSprite)>,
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

		Self {
			_layout: layout,
			pipeline,
			buffers: [None, None],
			capacities: [0; 2],
			counts: [0; 2],
			sorted: Vec::new(),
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
		collect(scene, view, frustum, &mut self.sorted);
		self.items.clear();
		self.items.extend(self.sorted.iter().map(|(_, sprite)| *sprite));
		self.counts[frame] = self.items.len() as u32;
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
			let bytes = unsafe { std::slice::from_raw_parts(self.items.as_ptr() as *const u8, std::mem::size_of_val(self.items.as_slice())) };
			UploadBufferBuilder::new(buffer.as_mut(), bytes).time(TransferTime::Now).upload(uploader);
		}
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

/// The visible sprites of `scene` in the order they are drawn.
fn collect(scene: &Scene, view: &Mat4x4<f32>, frustum: &Frustum, out: &mut Vec<(SortKey, GpuSprite)>) {
	out.clear();
	for (entity, (sprite, transform, texture)) in
		scene.world().query::<(&Sprite, &WorldTransform, Option<&SpriteTexture>)>().without::<&InactiveInHierarchy>().iter()
	{
		if !sprite.visible || sprite.color[3] <= 0.0 {
			continue;
		}
		let Some(gpu) = gpu_sprite(sprite, &transform.0, texture) else { continue };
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

fn vec3(v: [f32; 4]) -> Vec3<f32> {
	Vec3::new(v[0], v[1], v[2])
}

/// `None` while the image is not loaded.
fn gpu_sprite(sprite: &Sprite, world: &Mat4x4<f32>, texture: Option<&SpriteTexture>) -> Option<GpuSprite> {
	let (texture_id, width, height) = if sprite.texture.is_empty() {
		(NO_TEXTURE, 1.0, 1.0)
	} else {
		let texture = texture?;
		(texture.texture_id?, texture.width.max(1) as f32, texture.height.max(1) as f32)
	};
	let [x, y, w, h] = if texture_id == NO_TEXTURE { [0.0, 0.0, 1.0, 1.0] } else { sprite.pixels(width, height) };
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
		_pad: [0; 2],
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
		let gpu = gpu_sprite(&sprite, &Mat4x4::IDENTITY, Some(&texture(64, 32))).unwrap();
		assert_eq!((gpu.right[0], gpu.up[1]), (1.0, 2.0));
		assert_eq!(gpu.origin, [-0.5, 0.0, 0.0, 1.0]);
		assert_eq!(gpu.uv, [0.5, 0.0, 0.25, 1.0]);
		assert!(gpu.uv_bounds[0] > 0.25 && gpu.uv_bounds[2] < 0.5);
		assert!(gpu_sprite(&sprite, &Mat4x4::IDENTITY, None).is_none());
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
		let mut out = Vec::new();
		collect(&scene, &view, &frustum, &mut out);
		let ids: Vec<f32> = out.iter().map(|(_, s)| s.color[0]).collect();
		assert_eq!(ids, [3.0, 2.0, 4.0, 1.0], "the sprite off the screen is left out");
	}
}
