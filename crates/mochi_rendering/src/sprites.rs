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
use mochi_files::msprite::SpriteGrid;
use mochi_material::SHADOW_BIAS;
use mochi_math::{Frustum, Mat4x4, Vec3};
use mochi_rhi::{
	self as rhi, AllocationCreate, AllocationLocation, BufferBuilder, BufferUsage, DepthStateBuilder, Format, PipelineGraphics, PipelineGraphicsBuilder,
	PipelineLayout, PipelineLayoutBuilder, PushConstantSlot, ShaderStage, TransferTime, UploadBufferBuilder, VT,
};

use crate::system::FRAME_SLOTS;
use crate::graph::GraphTexture;
use crate::shaders::{SPRITE_FRAG, SPRITE_SHADOW_FRAG, SPRITE_SHADOW_VERT, SPRITE_VERT};
use crate::{HDR_COLOR_FORMAT, LitSprite, LitSpriteTextures, Sprite, SpriteAnimatorState, SpriteFilter, SpriteTexture, TilemapState};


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
	/// 0, or 1 more than where its [`TileHeader`] begins; `uv` then counts cells.
	map: u32,
}

const _: () = {
	assert!(std::mem::size_of::<GpuSprite>() == 164);
};

/// What comes before the cells of a tilemap: its columns and rows, the columns of the sheet, and its grid.
type TileHeader = [u32; 9];

/// A tilemap in the buffer of tiles, by its [`TilemapState::version`].
type MapKey = (Entity, u64);


#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
struct SpritePushConstants {
	scene_address: u64,
	data_address: u64,
	tiles_address: u64,
	depth_tex_id: u32,
	_pad: u32,
	inv_screen_size: [f32; 2],
}

unsafe impl rhi::NoUninit for SpritePushConstants {}

const _: () = {
	assert!(std::mem::size_of::<SpritePushConstants>() == 40);
};


#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct CasterPushConstants {
	view_proj: [f32; 16],
	data_address: u64,
	tiles_address: u64,
	first: u32,
	_pad: u32,
}

unsafe impl rhi::NoUninit for CasterPushConstants {}

const _: () = {
	assert!(std::mem::size_of::<CasterPushConstants>() == 88);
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
	buffers: [FrameBuffer; FRAME_SLOTS],
	counts: [u32; FRAME_SLOTS],
	/// They follow the visible sprites in the buffer.
	caster_counts: [u32; FRAME_SLOTS],
	/// The cells of the tilemaps, and which ones the buffers hold.
	tile_buffers: [FrameBuffer; FRAME_SLOTS],
	uploaded_maps: [Vec<MapKey>; FRAME_SLOTS],
	collected: Collected,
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
			buffers: Default::default(),
			counts: [0; FRAME_SLOTS],
			caster_counts: [0; FRAME_SLOTS],
			tile_buffers: Default::default(),
			uploaded_maps: Default::default(),
			collected: Collected::default(),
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
		let found = &mut self.collected;
		found.collect(scene, view, frustum);
		self.items.clear();
		self.items.extend(found.sorted.iter().map(|(_, sprite)| *sprite));
		self.counts[frame] = self.items.len() as u32;
		self.items.extend(found.casters.iter().map(|c| c.sprite));
		self.caster_counts[frame] = found.casters.len() as u32;
		self.buffers[frame].upload(alloc, uploader, bytes_of(&self.items));
		if self.uploaded_maps[frame] != found.maps {
			self.uploaded_maps[frame].clone_from(&found.maps);
			self.tile_buffers[frame].upload(alloc, uploader, bytes_of(&tile_data(scene, &found.maps)));
		}
	}

	/// Changes with the shadows that sprites cast in this view. 0 if there are none.
	pub(crate) fn caster_signature(&self, view_proj: &[f32; 16]) -> u64 {
		if self.collected.casters.is_empty() {
			return 0;
		}
		let frustum = Frustum::from_view_projection(&Mat4x4::from(*view_proj));
		let mut hasher = std::hash::DefaultHasher::new();
		for caster in self.collected.casters.iter().filter(|c| c.sprite.is_in(&frustum)) {
			caster.signature.hash(&mut hasher);
		}
		hasher.finish()
	}

	/// Draws the sprites that cast shadows into the shadow map that is bound.
	pub(crate) fn record_casters(&self, pass: &mut dyn rhi::RecordGraphics, frame: usize, view_proj: [f32; 16]) {
		let count = self.caster_counts[frame];
		if count == 0 {
			return;
		}
		let pc = CasterPushConstants {
			view_proj,
			data_address: self.buffers[frame].address(),
			tiles_address: self.tile_buffers[frame].address(),
			first: self.counts[frame],
			_pad: 0,
		};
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
		if color.desc.format != HDR_COLOR_FORMAT {
			mochi_warn!("SpriteRenderer: unexpected scene color format {:?}, skipping", color.desc.format);
			return;
		}
		let pc = SpritePushConstants {
			scene_address,
			data_address: self.buffers[frame].address(),
			tiles_address: self.tile_buffers[frame].address(),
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


/// A buffer that the CPU writes and that grows with its content.
#[derive(Default)]
struct FrameBuffer {
	buffer: Option<Box<dyn rhi::Buffer>>,
	capacity: usize,
}

impl FrameBuffer {
	fn upload(&mut self, alloc: &dyn rhi::Allocator, uploader: &dyn rhi::Uploader, bytes: &[u8]) {
		if bytes.is_empty() {
			return;
		}
		if self.buffer.is_none() || self.capacity < bytes.len() {
			self.capacity = bytes.len().max(4096).next_power_of_two();
			self.buffer = Some(
				BufferBuilder::new(self.capacity as u64)
					.usage(BufferUsage::StorageBuffer | BufferUsage::DeviceAddress)
					.create(AllocationCreate::Mapped)
					.location(AllocationLocation::Auto)
					.build(alloc),
			);
		}
		if let Some(buffer) = &mut self.buffer {
			UploadBufferBuilder::new(buffer.as_mut(), bytes).time(TransferTime::Now).upload(uploader);
		}
	}

	fn address(&self) -> u64 {
		self.buffer.as_ref().map_or(0, |b| b.address())
	}
}

fn bytes_of<T: Copy>(items: &[T]) -> &[u8] {
	unsafe { std::slice::from_raw_parts(items.as_ptr() as *const u8, std::mem::size_of_val(items)) }
}

fn tile_header(state: &TilemapState) -> Option<TileHeader> {
	let (map, sheet) = state.map()?;
	let SpriteGrid { cell, margin, spacing } = sheet.sheet().grid;
	Some([map.columns, map.rows, sheet.columns(), cell[0], cell[1], margin[0], margin[1], spacing[0], spacing[1]])
}

fn tile_data(scene: &Scene, maps: &[MapKey]) -> Vec<u32> {
	let mut data = Vec::new();
	for (entity, _) in maps {
		if let Ok(state) = scene.world().get::<&TilemapState>(*entity)
			&& let (Some(header), Some((map, _))) = (tile_header(&state), state.map())
		{
			data.extend_from_slice(&header);
			data.extend_from_slice(&map.cells);
		}
	}
	data
}


struct Caster {
	sprite: GpuSprite,
	/// Of all that its shadow depends on.
	signature: u64,
}

/// What a frame draws.
#[derive(Default)]
struct Collected {
	/// The visible sprites in the order they are drawn.
	sorted: Vec<(SortKey, GpuSprite)>,
	/// The sprites that cast shadows, also from off the screen.
	casters: Vec<Caster>,
	/// The tilemaps among them, in the order of the buffer of tiles.
	maps: Vec<MapKey>,
}

impl Collected {
	fn collect(&mut self, scene: &Scene, view: &Mat4x4<f32>, frustum: &Frustum) {
		self.sorted.clear();
		self.casters.clear();
		self.maps.clear();
		let mut tiles = 0;
		for (entity, (sprite, transform, texture, animator, tilemap, lit, maps)) in scene
			.world()
			.query::<(
				&Sprite,
				&WorldTransform,
				Option<&SpriteTexture>,
				Option<&SpriteAnimatorState>,
				Option<&TilemapState>,
				Option<&LitSprite>,
				Option<&LitSpriteTextures>,
			)>()
			.without::<&InactiveInHierarchy>()
			.iter()
		{
			if !sprite.visible || sprite.color[3] <= 0.0 {
				continue;
			}
			let header = tilemap.and_then(tile_header);
			let frame = header.map(|h| [0.0, 0.0, h[3] as f32, h[4] as f32]).or(animator.and_then(|a| a.region()));
			let Some(mut gpu) = gpu_sprite(sprite, &transform.0, texture, frame) else { continue };
			let mut version = 0;
			if let (Some(header), Some(tilemap)) = (header, tilemap) {
				gpu.spread(sprite.pivot, header[0], header[1]);
				gpu.map = tiles + 1;
				tiles += header.len() as u32 + header[0] * header[1];
				version = tilemap.version();
				self.maps.push((entity, version));
			}
			if let Some(lit) = lit {
				gpu.set_light(lit, maps);
				if lit.cast_shadows {
					self.casters.push(Caster { sprite: gpu, signature: gpu.shadow_signature(version) });
				}
			}
			if !gpu.is_in(frustum) {
				continue;
			}
			let key = SortKey {
				layer: sprite.layer,
				order: sprite.order,
				depth: -(*view * transform.translation()).z,
				entity,
			};
			self.sorted.push((key, gpu));
		}
		self.sorted.sort_unstable_by(|(a, _), (b, _)| a.compare(b));
	}
}

impl GpuSprite {
	/// Makes a sprite that is one tile into a map of them.
	fn spread(&mut self, pivot: [f32; 2], columns: u32, rows: u32) {
		let (x, y) = (columns as f32, rows as f32);
		for i in 0..3 {
			self.origin[i] -= self.right[i] * pivot[0] * (x - 1.0) + self.up[i] * pivot[1] * (y - 1.0);
			self.right[i] *= x;
			self.up[i] *= y;
		}
		self.uv = [0.0, 0.0, x, y];
	}

	fn is_in(&self, frustum: &Frustum) -> bool {
		let half = (vec3(self.right) + vec3(self.up)) * 0.5;
		let half_other = (vec3(self.right) - vec3(self.up)) * 0.5;
		frustum.intersects_sphere(vec3(self.origin) + half, half.length().max(half_other.length()))
	}

	/// Leaves out the light on it, which may change in every frame.
	fn shadow_signature(&self, map_version: u64) -> u64 {
		let mut hasher = std::hash::DefaultHasher::new();
		[self.origin, self.right, self.up, self.uv].map(|v| v.map(f32::to_bits)).hash(&mut hasher);
		(self.texture_id, self.color[3].to_bits(), map_version).hash(&mut hasher);
		hasher.finish()
	}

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

	use mochi_files::msprite::SpriteSheet;
	use mochi_files::mtilemap::TilemapFile;

	use super::*;
	use crate::{Camera, LoadedSpriteSheet};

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
	fn a_tilemap_is_one_sprite_of_all_its_tiles() {
		let sheet = SpriteSheet { grid: SpriteGrid { cell: [16, 8], margin: [1, 2], spacing: [3, 4] }, texture: "a.png".into(), ..Default::default() };
		let sheet = Arc::new(LoadedSpriteSheet::new(sheet, 64, 32).unwrap());
		let map = TilemapFile { sheet: String::new(), columns: 3, rows: 2, cells: vec![1, 2, 3, 0, 0, 1] };
		let state = TilemapState::new(String::new(), Some((map, sheet)));

		let mut scene = Scene::new();
		let sprite = Sprite { size: [2.0, 0.0], pivot: [0.0, 1.0], ..Default::default() };
		let lit = LitSprite { cast_shadows: true, ..Default::default() };
		let map = scene.world_mut().spawn((LocalTransform::default(), sprite, texture(64, 32), state, lit));
		scene.propagate_transforms();
		let frustum = Frustum::from_view_projection(&Camera::orthographic(10.0, -10.0, 100.0).projection_matrix(1.0));
		let mut found = Collected::default();
		found.collect(&scene, &Mat4x4::IDENTITY, &frustum);
		let gpu = found.sorted[0].1;
		assert_eq!((gpu.map, gpu.uv, gpu.right[0], gpu.up[1]), (1, [0.0, 0.0, 3.0, 2.0], 6.0, 2.0));
		assert_eq!(gpu.origin, [0.0, -2.0, 0.0, 1.0]);
		assert_eq!(tile_data(&scene, &found.maps), [3, 2, 3, 16, 8, 1, 2, 3, 4, 1, 2, 3, 0, 0, 1]);

		let (maps, shadow) = (found.maps.clone(), found.casters[0].signature);
		assert!(scene.world().get::<&mut TilemapState>(map).unwrap().set_tile(0, 0, None));
		found.collect(&scene, &Mat4x4::IDENTITY, &frustum);
		assert!(found.maps != maps && found.casters[0].signature != shadow);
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
		let mut found = Collected::default();
		found.collect(&scene, &view, &frustum);
		let ids: Vec<f32> = found.sorted.iter().map(|(_, s)| s.color[0]).collect();
		assert_eq!(ids, [3.0, 2.0, 4.0, 1.0], "the sprite off the screen is left out");
		assert!(found.casters.is_empty() && found.sorted.iter().all(|(_, s)| s.lit == 0));
	}

	#[test]
	fn shadows_are_cast_from_off_the_screen_and_redrawn_when_they_change() {
		let mut scene = Scene::new();
		let lit = LitSprite { cast_shadows: true, volume: 1.0, ..Default::default() };
		let entity = scene.world_mut().spawn((LocalTransform::new(Vec3::new(50.0, 0.0, 0.0)), Sprite::default(), lit));
		scene.propagate_transforms();
		let frustum = Frustum::from_view_projection(&Camera::orthographic(10.0, 0.1, 100.0).projection_matrix(1.0));
		let mut found = Collected::default();
		let mut drawn = |scene: &Scene| {
			found.collect(scene, &Mat4x4::IDENTITY, &frustum);
			assert!(found.sorted.is_empty());
			let caster = &found.casters[0];
			assert_eq!((found.casters.len(), caster.sprite.lit, caster.sprite.volume), (1, 1, 0.0), "a plain rectangle is flat");
			caster.signature
		};
		let first = drawn(&scene);
		scene.world().get::<&mut LitSprite>(entity).unwrap().emissive = 3.0;
		assert_eq!(drawn(&scene), first);
		scene.world().get::<&mut Sprite>(entity).unwrap().size = [2.0, 1.0];
		assert_ne!(drawn(&scene), first);
	}
}
