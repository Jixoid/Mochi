// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;

use mochi_ecs::{Component, InactiveInHierarchy, hecs::World};
use mochi_except::mochi_warn;
use mochi_files::asset_path::cooked_path;
use mochi_files::msprite::{SpriteClip, SpriteSheet};
use mochi_math::Vec3;

use super::{LitSprite, Sprite};


/// Plays the clips of a sprite sheet on the [`Sprite`] of the entity. The sheet decides the image and the region of the
/// sprite, and the maps of its [`LitSprite`].
#[derive(Component, Clone, Debug, PartialEq)]
#[component(category = "2D")]
pub struct SpriteAnimator {
	#[reflect(asset = "spritesheet")]
	pub sheet: String,
	/// The first clip of the sheet if it is empty.
	pub clip: String,
	#[reflect(range(0.0, 100.0))]
	pub speed: f32,
}

impl Default for SpriteAnimator {
	fn default() -> Self {
		Self { sheet: String::new(), clip: String::new(), speed: 1.0 }
	}
}

/// A [`SpriteSheet`] whose image is known.
#[derive(Clone, Debug)]
pub struct LoadedSpriteSheet {
	sheet: SpriteSheet,
	/// What each clip shows, in pixels.
	regions: Vec<Vec<[f32; 4]>>,
	/// Columns and rows of the grid.
	cells: [u32; 2],
}

impl LoadedSpriteSheet {
	pub fn new(sheet: SpriteSheet, width: u32, height: u32) -> Result<Self, String> {
		sheet.validate()?;
		let regions = sheet.clips.iter().map(|clip| sheet.clip_regions(clip, width, height)).collect::<Result<_, _>>()?;
		let cells = sheet.grid.count(width, height);
		Ok(Self { sheet, regions, cells })
	}

	pub fn sheet(&self) -> &SpriteSheet {
		&self.sheet
	}

	pub fn tile_count(&self) -> u32 {
		self.cells[0] * self.cells[1]
	}

	pub(crate) fn columns(&self) -> u32 {
		self.cells[0]
	}

	/// The images of `lit` with those of the sheet in their place; see [`LitSprite::images`].
	pub fn images<'a>(&'a self, lit: &'a LitSprite) -> [(&'a str, bool); 4] {
		let mut images = lit.images();
		for (image, own) in images.iter_mut().zip([&self.sheet.normal_map, &self.sheet.surface_map, &self.sheet.emissive_map]) {
			if !own.is_empty() {
				image.0 = own;
			}
		}
		images
	}

	/// The cooked path of its image.
	pub fn texture(&self) -> String {
		cooked_path(&self.sheet.texture)
	}
}

/// The runtime side of a [`SpriteAnimator`], added by the asset manager.
#[derive(Clone, Debug)]
pub struct SpriteAnimatorState {
	/// The [`SpriteAnimator::sheet`] this was loaded for.
	path: String,
	/// `None` if it could not be loaded.
	sheet: Option<Arc<LoadedSpriteSheet>>,
	/// The [`SpriteAnimator::clip`] that plays.
	wanted: Option<String>,
	clip: usize,
	/// In frames since the clip began, and never past its end.
	time: f32,
	finished: bool,
	fired: Vec<String>,
}

impl SpriteAnimatorState {
	pub fn new(path: String, sheet: Option<Arc<LoadedSpriteSheet>>) -> Self {
		Self { path, sheet, wanted: None, clip: 0, time: 0.0, finished: false, fired: Vec::new() }
	}

	pub fn path(&self) -> &str {
		&self.path
	}

	fn playing(&self) -> Option<(&SpriteClip, &[[f32; 4]])> {
		let sheet = self.sheet.as_ref()?;
		Some((sheet.sheet.clips.get(self.clip)?, &sheet.regions[self.clip]))
	}

	/// Plays the clip from its beginning at the next update.
	pub fn restart(&mut self) {
		self.wanted = None;
		self.finished = false;
	}

	/// Whether a clip that does not loop has shown its last frame.
	pub fn finished(&self) -> bool {
		self.finished
	}

	/// The frame of the clip that is shown, from 0.
	pub fn frame(&self) -> usize {
		self.playing().map_or(0, |(_, regions)| (self.time as usize).min(regions.len() - 1))
	}

	/// Whether the clip came to a frame with this event in the last update.
	pub fn event_fired(&self, name: &str) -> bool {
		self.fired.iter().any(|f| f == name)
	}

	/// The sheet, once it is loaded.
	pub fn sheet(&self) -> Option<&LoadedSpriteSheet> {
		self.sheet.as_deref()
	}

	pub(crate) fn region(&self) -> Option<[f32; 4]> {
		Some(self.playing()?.1[self.frame()])
	}

	/// Where the named point of the clip is now, from the entity and before its transform.
	pub fn point(&self, name: &str, sprite: &Sprite) -> Option<Vec3<f32>> {
		let (clip, _) = self.playing()?;
		let points = clip.points.get(name)?;
		let [px, py] = *points.get(self.frame()).or(points.first())?;
		let [_, _, w, h] = self.region()?;
		let [size_x, size_y] = sprite.world_size(w, h);
		// The middle of the pixel.
		let (mut x, mut y) = ((px + 0.5) / w, 1.0 - (py + 0.5) / h);
		if sprite.flip_x {
			x = 1.0 - x;
		}
		if sprite.flip_y {
			y = 1.0 - y;
		}
		Some(Vec3::new((x - sprite.pivot[0]) * size_x, (y - sprite.pivot[1]) * size_y, 0.0))
	}

	/// Begins the clip that `animator` asks for. False if it is already playing.
	pub fn select(&mut self, animator: &SpriteAnimator) -> bool {
		let Some(sheet) = self.sheet.clone().filter(|_| self.wanted.as_ref() != Some(&animator.clip)) else {
			return false;
		};
		let clips = &sheet.sheet.clips;
		self.wanted = Some(animator.clip.clone());
		if clips.is_empty() {
			mochi_warn!("Sprite sheet '{}' has no clips", self.path);
			return false;
		}
		self.clip = clips.iter().position(|c| c.name == animator.clip).unwrap_or_else(|| {
			if !animator.clip.is_empty() {
				mochi_warn!("Sprite sheet '{}' has no clip '{}'", self.path, animator.clip);
			}
			0
		});
		self.time = 0.0;
		self.finished = false;
		self.fire(&clips[self.clip], 0, 0);
		true
	}

	fn update(&mut self, animator: &SpriteAnimator, dt: f32) {
		self.fired.clear();
		if self.select(animator) {
			return;
		}
		let Some(sheet) = self.sheet.clone() else { return };
		let Some(clip) = sheet.sheet.clips.get(self.clip) else { return };
		let count = clip.frame_count();
		let before = self.time as usize;
		let time = self.time + dt * animator.speed.max(0.0) * clip.fps;
		if clip.looping {
			// A long pause does not repeat events of the same frame.
			let now = (time as usize).min(before + count);
			self.fire(clip, before + 1, now);
			self.time = time % count as f32;
		} else {
			self.fire(clip, before + 1, (time as usize).min(count - 1));
			self.finished = time >= count as f32;
			self.time = time.min(count as f32);
		}
	}

	/// The events of the frames `from` to `to`, which may run into the next rounds of the clip.
	fn fire(&mut self, clip: &SpriteClip, from: usize, to: usize) {
		for frame in from..=to {
			let frame = (frame % clip.frame_count()) as u32;
			self.fired.extend(clip.events.iter().filter(|(_, at)| at.contains(&frame)).map(|(name, _)| name.clone()));
		}
	}
}

/// Plays all [`SpriteAnimator`]s on by `dt` seconds.
pub fn update_sprite_animators(world: &mut World, dt: f32) {
	for (_, (animator, state)) in world.query_mut::<(&SpriteAnimator, &mut SpriteAnimatorState)>().without::<&InactiveInHierarchy>() {
		state.update(animator, dt);
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	fn state() -> SpriteAnimatorState {
		let clip = |name: &str, frames: &[u32], looping| SpriteClip { name: name.into(), frames: frames.to_vec(), fps: 10.0, looping, ..Default::default() };
		let mut walk = clip("walk", &[0, 1, 2], true);
		walk.events.insert("step".into(), vec![1]);
		walk.points.insert("hand".into(), vec![[0.0, 0.0], [7.0, 7.0], [3.5, 3.5]]);
		let mut sheet = SpriteSheet { texture: "a.png".into(), clips: vec![walk, clip("fall", &[3, 2], false)], ..Default::default() };
		sheet.grid.cell = [8, 8];
		let loaded = LoadedSpriteSheet::new(sheet.clone(), 16, 16).unwrap();
		assert!(LoadedSpriteSheet::new(sheet, 16, 8).is_err());
		SpriteAnimatorState::new("a.msprite.ron".into(), Some(Arc::new(loaded)))
	}

	#[test]
	fn clips_loop_or_stop_at_their_last_frame() {
		let mut s = state();
		let mut animator = SpriteAnimator::default();
		s.update(&animator, 0.5);
		assert_eq!((s.frame(), s.event_fired("step")), (0, false), "a clip begins at its first frame");
		s.update(&animator, 0.15);
		assert_eq!((s.frame(), s.region(), s.event_fired("step")), (1, Some([8.0, 0.0, 8.0, 8.0]), true));
		s.update(&animator, 0.01);
		assert!(!s.event_fired("step"));
		s.update(&animator, 0.2);
		assert_eq!(s.frame(), 0);
		s.update(&animator, 10.0);
		assert_eq!(s.fired.len(), 1);

		animator.clip = "fall".into();
		s.update(&animator, 1.0);
		assert_eq!((s.frame(), s.region(), s.finished()), (0, Some([8.0, 8.0, 8.0, 8.0]), false));
		s.update(&animator, 0.15);
		assert_eq!((s.frame(), s.finished()), (1, false), "the last frame is shown for its time");
		s.update(&animator, 5.0);
		assert_eq!((s.frame(), s.finished()), (1, true));
		s.restart();
		s.update(&animator, 0.0);
		assert_eq!((s.frame(), s.finished()), (0, false));
	}

	#[test]
	fn points_follow_the_frame_and_the_sprite() {
		let mut s = state();
		s.update(&SpriteAnimator::default(), 0.0);
		let mut sprite = Sprite { size: [2.0, 0.0], pivot: [0.5, 0.0], ..Default::default() };
		assert_eq!(s.point("hand", &sprite), Some(Vec3::new(-0.875, 1.875, 0.0)));
		sprite.flip_x = true;
		assert_eq!(s.point("hand", &sprite), Some(Vec3::new(0.875, 1.875, 0.0)));
		s.update(&SpriteAnimator::default(), 0.25);
		assert_eq!(s.point("hand", &sprite), Some(Vec3::new(0.0, 1.0, 0.0)));
		assert_eq!(s.point("foot", &sprite), None);
	}
}
