// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use crate::{Attenuation, VoiceHandle};
use mochi_ecs::Component;
use mochi_math::Vec3;


#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AudioRequest {
	Play,
	Stop,
	Pause,
	Resume,
}


/// A positional sound emitter. Playback is driven by the engine's audio sync each frame.
#[derive(Component, Clone, Debug, PartialEq)]
#[component(category = "Audio")]
pub struct AudioSource {
	/// Project path of the clip.
	#[reflect(asset = "audio")]
	pub clip: String,
	pub bus: String,
	pub volume: f32,
	pub pitch: f32,
	pub looping: bool,
	pub autoplay: bool,
	pub spatial: bool,
	pub attenuation: Attenuation,
	pub min_distance: f32,
	pub max_distance: f32,
	/// Doppler pitch-shift strength; 0 disables it.
	pub doppler: f32,
	pub stream: bool,

	/// Pending transport request, consumed by the engine.
	#[reflect(skip)]
	pub request: Option<AudioRequest>,

	// Runtime state owned by the engine.
	#[reflect(skip)]
	pub voice: Option<VoiceHandle>,
	#[reflect(skip)]
	pub playing: bool,
	#[reflect(skip)]
	pub paused: bool,
	#[reflect(skip)]
	pub autoplayed: bool,
	#[reflect(skip)]
	pub last_position: Option<Vec3<f32>>,
}

impl Default for AudioSource {
	fn default() -> Self {
		Self {
			clip: String::new(),
			bus: "SFX".to_string(),
			volume: 1.0,
			pitch: 1.0,
			looping: false,
			autoplay: true,
			spatial: true,
			attenuation: Attenuation::Inverse,
			min_distance: 1.0,
			max_distance: 50.0,
			doppler: 1.0,
			stream: false,
			request: None,
			voice: None,
			playing: false,
			paused: false,
			autoplayed: false,
			last_position: None,
		}
	}
}

impl AudioSource {
	pub fn new(clip: impl Into<String>) -> Self {
		Self {
			clip: clip.into(),
			..Default::default()
		}
	}

	pub fn play(&mut self) {
		self.request = Some(AudioRequest::Play);
	}

	pub fn stop(&mut self) {
		self.request = Some(AudioRequest::Stop);
	}

	pub fn pause(&mut self) {
		self.request = Some(AudioRequest::Pause);
	}

	pub fn resume(&mut self) {
		self.request = Some(AudioRequest::Resume);
	}

	pub fn is_playing(&self) -> bool {
		self.playing && !self.paused
	}

	/// Settings without runtime state, for duplicating an entity.
	pub fn fresh_copy(&self) -> Self {
		Self {
			request: None,
			voice: None,
			playing: false,
			paused: false,
			autoplayed: false,
			last_position: None,
			..self.clone()
		}
	}
}


/// Marks the entity whose transform the audio listener follows.
#[derive(Component, Copy, Clone, Debug, PartialEq, Eq)]
#[component(category = "Audio")]
pub struct AudioListener {
	pub active: bool,
}

impl Default for AudioListener {
	fn default() -> Self {
		Self { active: true }
	}
}
