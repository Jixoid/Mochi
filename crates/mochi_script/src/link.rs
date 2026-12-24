// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın



use mochi_input::Binding;
use mochi_rendering::{AntiAliasingMode, HudDraw, HudFonts};
use mochi_rhi::MsaaSamples;

use crate::api::{AudioBusRequest, PostProcessRequest, SceneRequest, SoundPlayRequest};


/// A request from a script that the engine carries out after the scripts of a step have run.
#[derive(Clone, Debug)]
pub enum EngineCommand {
	PostProcess(PostProcessRequest),
	Scene(SceneRequest),
	PlaySound(SoundPlayRequest),
	StopMusic,
	AudioBus(AudioBusRequest),
	/// Freezes simulation time for the given seconds (the longest request of a step wins).
	Hitstop(f32),
	CaptureCursor(bool),
	BindAction(String, Binding),
	ClearAction(String),
	AntiAliasing(AntiAliasingMode),
	Msaa(MsaaSamples),
	FrameGeneration(bool),
	Exit,
}

/// Engine state that scripts read; the engine and its host keep it current.
#[derive(Clone, Debug)]
pub struct EngineStatus {
	/// Multiplier of simulation time, 0..=4; scripts set it directly.
	pub time_scale: f32,
	pub hitstop_active: bool,
	pub msaa: MsaaSamples,
	pub aa_mode: AntiAliasingMode,
	pub frame_generation: bool,
	pub cursor_captured: bool,
	/// Size of the window the HUD is drawn on, in pixels.
	pub screen_size: (f32, f32),
	/// Volume in dB of every audio bus.
	pub bus_volumes: Vec<(String, f32)>,
}

impl Default for EngineStatus {
	fn default() -> Self {
		Self {
			time_scale: 1.0,
			hitstop_active: false,
			msaa: MsaaSamples::Off,
			aa_mode: AntiAliasingMode::default(),
			frame_generation: false,
			cursor_captured: false,
			screen_size: (1280.0, 720.0),
			bus_volumes: Vec::new(),
		}
	}
}

/// What one engine's scripts send to it and read from it. Each [`ScriptSystem`](crate::ScriptSystem) owns one, so
/// engines in one process (a game and the Studio viewport) never see each other's requests.
#[derive(Default)]
pub struct EngineLink {
	pub commands: Vec<EngineCommand>,
	pub status: EngineStatus,
	/// The HUD drawn by scripts since the last frame was rendered.
	pub hud: HudDraw,
	pub fonts: HudFonts,
}

impl EngineLink {
	pub fn take_commands(&mut self) -> Vec<EngineCommand> {
		std::mem::take(&mut self.commands)
	}

	pub fn take_hud(&mut self) -> HudDraw {
		std::mem::take(&mut self.hud)
	}
}
