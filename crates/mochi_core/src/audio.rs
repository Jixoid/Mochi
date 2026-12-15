// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use mochi_asset::AssetManager;
use mochi_audio::{AudioClip, AudioSystem, MASTER_BUS, StreamSource, VoiceHandle, VoiceParams, VoiceState};
use mochi_except::*;
use mochi_math::Vec3;
use mochi_scene::{
	AudioListenerComponent, AudioRequest, AudioSourceComponent, CameraComponent, Entity, GlobalTransformComponent, Scene,
	TransformComponent,
};
use mochi_script::api::AudioBusRequest;
use crate::config::ProjectConfig;


/// Bus for script one-shots; falls back to `Master` when the project has no such bus.
pub(crate) const ONE_SHOT_BUS: &str = "SFX";

const SPEED_OF_SOUND: f32 = 343.0;
/// Position jumps faster than this are teleports, not motion, and get no Doppler shift.
const MAX_DOPPLER_SPEED: f32 = SPEED_OF_SOUND * 0.5;


/// Decoded clips by path; failed paths are remembered so they are reported once, not every frame.
#[derive(Default)]
pub(crate) struct ClipCache {
	clips: HashMap<String, Arc<AudioClip>>,
	/// Encoded bytes of streamed files that are not loose on disk (e.g. inside an `.mpak`).
	encoded: HashMap<String, Arc<[u8]>>,
	failed: HashSet<String>,
}

impl ClipCache {
	/// A loose file streams straight from disk; anything else streams from its encoded bytes in memory.
	pub(crate) fn stream_source(&mut self, assets: &AssetManager, config: &ProjectConfig, path: &str) -> Option<StreamSource> {
		let extension = std::path::Path::new(path)
			.extension()
			.and_then(|e| e.to_str())
			.map(str::to_ascii_lowercase);
		if let Some(bytes) = self.encoded.get(path) {
			return Some(StreamSource::Memory {
				bytes: Arc::clone(bytes),
				extension,
			});
		}
		if self.failed.contains(path) {
			return None;
		}
		let disk = config.resolve_path(path);
		if disk.is_file() {
			return Some(StreamSource::File(disk));
		}
		match assets.read_bytes(path) {
			Ok(bytes) => {
				let bytes: Arc<[u8]> = Arc::from(bytes);
				self.encoded.insert(path.to_string(), Arc::clone(&bytes));
				Some(StreamSource::Memory { bytes, extension })
			}
			Err(_) => {
				mochi_warn!("Failed to open audio stream '{path}'");
				self.failed.insert(path.to_string());
				None
			}
		}
	}

	pub(crate) fn get(&mut self, assets: &AssetManager, config: &ProjectConfig, path: &str) -> Option<Arc<AudioClip>> {
		if let Some(clip) = self.clips.get(path) {
			return Some(Arc::clone(clip));
		}
		if self.failed.contains(path) {
			return None;
		}
		let decoded = assets
			.read_bytes(path)
			.ok()
			.and_then(|bytes| AudioClip::from_memory(&bytes).ok())
			.or_else(|| AudioClip::from_file(config.resolve_path(path)).ok());
		match decoded {
			Some(clip) => {
				let clip = Arc::new(clip);
				self.clips.insert(path.to_string(), Arc::clone(&clip));
				Some(clip)
			}
			None => {
				mochi_warn!("Failed to load audio clip '{path}'");
				self.failed.insert(path.to_string());
				None
			}
		}
	}
}


/// Per-frame bridge between ECS audio components and the [`AudioSystem`].
#[derive(Default)]
pub(crate) struct AudioSync {
	pub(crate) clips: ClipCache,
	/// Voices started by scene components; a voice whose entity or component disappeared is stopped.
	scene_voices: HashMap<Entity, VoiceHandle>,
	/// Voices started by `play_music`; `stop_music` stops all of them.
	music: Vec<VoiceHandle>,
	listener_prev: Option<Vec3<f32>>,
	buses_published: bool,
}

struct ListenerPose {
	position: Vec3<f32>,
	forward: Vec3<f32>,
	up: Vec3<f32>,
	velocity: Vec3<f32>,
}

fn world_position(global: Option<&GlobalTransformComponent>, local: Option<&TransformComponent>) -> Option<Vec3<f32>> {
	global.map(|g| g.translation()).or_else(|| local.map(|t| t.translation))
}

fn velocity(prev: Option<Vec3<f32>>, now: Vec3<f32>, dt: f32) -> Vec3<f32> {
	match prev {
		Some(p) if dt > 1e-5 => {
			let v = (now - p) / dt;
			if v.length() > MAX_DOPPLER_SPEED { Vec3::ZERO } else { v }
		}
		_ => Vec3::ZERO,
	}
}

/// Pitch multiplier for a source moving relative to the listener, scaled by `strength`.
fn doppler_factor(source_pos: Vec3<f32>, source_vel: Vec3<f32>, listener: &ListenerPose, strength: f32) -> f32 {
	if strength <= 0.0 {
		return 1.0;
	}
	let to_listener = listener.position - source_pos;
	let dist = to_listener.length();
	if dist < 1e-3 {
		return 1.0;
	}
	let u = to_listener / dist;
	let v_listener = listener.velocity.dot(&u);
	let v_source = source_vel.dot(&u);
	let shift = (SPEED_OF_SOUND - v_listener) / (SPEED_OF_SOUND - v_source).max(1.0);
	(1.0 + (shift - 1.0) * strength).clamp(0.5, 2.0)
}

impl AudioSync {
	fn listener_pose(&mut self, scene: &Scene, dt: f32) -> Option<ListenerPose> {
		let world = scene.world();
		let from_global = |g: &GlobalTransformComponent| {
			let m = g.matrix();
			let forward = Vec3::new(-m.rows[0].z, -m.rows[1].z, -m.rows[2].z).normalize();
			let up = Vec3::new(m.rows[0].y, m.rows[1].y, m.rows[2].y).normalize();
			(g.translation(), forward, up)
		};

		let mut pose = world
			.query::<(&AudioListenerComponent, &GlobalTransformComponent)>()
			.iter()
			.find(|(_, (l, _))| l.active)
			.map(|(_, (_, g))| from_global(g));
		if pose.is_none() {
			pose = world
				.query::<(&CameraComponent, &GlobalTransformComponent)>()
				.iter()
				.find(|(_, (c, _))| c.is_active)
				.map(|(_, (_, g))| from_global(g));
		}
		if pose.is_none()
			&& let Some((_, tf, _)) = scene.active_camera()
		{
			pose = Some((
				tf.translation,
				tf.rotation * Vec3::new(0.0, 0.0, -1.0),
				tf.rotation * Vec3::new(0.0, 1.0, 0.0),
			));
		}

		let (position, forward, up) = pose?;
		let velocity = velocity(self.listener_prev, position, dt);
		self.listener_prev = Some(position);
		Some(ListenerPose {
			position,
			forward,
			up,
			velocity,
		})
	}

	pub(crate) fn update(&mut self, audio: &mut AudioSystem, scene: &mut Scene, assets: &AssetManager, config: &ProjectConfig, dt: f32) {
		let listener = self.listener_pose(scene, dt);
		if let Some(l) = &listener {
			audio.set_listener_transform(l.position, l.forward, l.up);
		}

		let mut live = HashMap::with_capacity(self.scene_voices.len());
		let world = scene.world_mut();
		for (entity, (source, global, local)) in world
			.query::<(&mut AudioSourceComponent, Option<&GlobalTransformComponent>, Option<&TransformComponent>)>()
			.iter()
		{
			let position = world_position(global, local).unwrap_or(Vec3::ZERO);
			let source_vel = velocity(source.last_position, position, dt);
			source.last_position = Some(position);

			// A voice the mixer finished (non-looping clip ended) is no longer ours.
			if let Some(h) = source.voice
				&& audio.voice_state(h) == VoiceState::Stopped
			{
				source.voice = None;
				source.playing = false;
				source.paused = false;
			}

			let mut request = source.request.take();
			if request.is_none() && source.autoplay && !source.autoplayed {
				request = Some(AudioRequest::Play);
			}
			match request {
				Some(AudioRequest::Play) => {
					source.autoplayed = true;
					if let Some(h) = source.voice.take() {
						audio.stop(h);
					}
					source.playing = false;
					source.paused = false;
					if !source.clip.is_empty() {
						let params = voice_params(audio, source, position, 1.0);
						let voice = if source.stream {
							self.clips
								.stream_source(assets, config, &source.clip)
								.map(|s| audio.play_stream(s, params))
						} else {
							self.clips.get(assets, config, &source.clip).map(|c| audio.play(c, params))
						};
						source.playing = voice.is_some();
						source.voice = voice;
					}
				}
				Some(AudioRequest::Stop) => {
					if let Some(h) = source.voice.take() {
						audio.stop(h);
					}
					source.playing = false;
					source.paused = false;
				}
				Some(AudioRequest::Pause) => {
					if let Some(h) = source.voice {
						audio.pause(h);
						source.paused = true;
					}
				}
				Some(AudioRequest::Resume) => {
					if let Some(h) = source.voice {
						audio.resume(h);
						source.paused = false;
					}
				}
				None => {}
			}

			if let Some(h) = source.voice {
				let doppler = match (&listener, source.spatial) {
					(Some(l), true) => doppler_factor(position, source_vel, l, source.doppler),
					_ => 1.0,
				};
				let params = voice_params(audio, source, position, doppler);
				if audio.voice_params(h) != Some(params) {
					audio.set_params(h, params);
				}
				live.insert(entity, h);
			}
		}

		for (entity, h) in self.scene_voices.drain() {
			if live.get(&entity) != Some(&h) {
				audio.stop(h);
			}
		}
		self.scene_voices = live;
	}

	pub(crate) fn apply_bus_requests(&mut self, audio: &mut AudioSystem, requests: Vec<AudioBusRequest>) {
		let changed = !requests.is_empty();
		for req in requests {
			let ok = match &req {
				AudioBusRequest::SetVolumeDb(bus, db) => audio.set_bus_volume_db(bus, *db),
				AudioBusRequest::SetMute(bus, mute) => audio.set_bus_mute(bus, *mute),
				AudioBusRequest::SetSolo(bus, solo) => audio.set_bus_solo(bus, *solo),
				AudioBusRequest::SetEffectParam { bus, index, param, value } => audio.set_bus_effect_param(bus, *index, param, *value),
				AudioBusRequest::SetEffectEnabled { bus, index, enabled } => audio.set_bus_effect_enabled(bus, *index, *enabled),
			};
			if !ok {
				mochi_warn!("Audio bus request had no effect (unknown bus, effect or parameter): {req:?}");
			}
		}
		if changed || !self.buses_published {
			self.buses_published = true;
			let volumes = audio
				.bus_names()
				.map(|n| (n.to_string(), audio.bus_volume_db(n).unwrap_or(0.0)))
				.collect();
			mochi_script::api::publish_bus_volumes(volumes);
		}
	}

	/// Script one-shots: clips by default, streams for music.
	pub(crate) fn play_requested_sounds(
		&mut self,
		audio: &mut AudioSystem,
		assets: &AssetManager,
		config: &ProjectConfig,
		requests: Vec<mochi_script::api::SoundPlayRequest>,
	) {
		self.music.retain(|h| audio.voice_state(*h) != VoiceState::Stopped);
		for req in requests {
			let bus = audio
				.bus_index(req.bus.as_deref().unwrap_or(ONE_SHOT_BUS))
				.or_else(|| audio.bus_index(MASTER_BUS))
				.unwrap_or(0);
			let params = VoiceParams {
				volume: req.volume,
				looping: req.looping,
				spatial: req.position.is_some(),
				position: req.position.unwrap_or(Vec3::ZERO),
				bus,
				..Default::default()
			};
			if req.stream {
				if let Some(source) = self.clips.stream_source(assets, config, &req.path) {
					self.music.push(audio.play_stream(source, params));
				}
			} else if let Some(clip) = self.clips.get(assets, config, &req.path) {
				audio.play(clip, params);
			}
		}
	}

	pub(crate) fn stop_music(&mut self, audio: &mut AudioSystem) {
		for h in self.music.drain(..) {
			audio.stop(h);
		}
	}

	/// Stops every component-driven voice (scene unload / shutdown).
	pub(crate) fn stop_scene_voices(&mut self, audio: &mut AudioSystem) {
		for (_, h) in self.scene_voices.drain() {
			audio.stop(h);
		}
	}
}

fn voice_params(audio: &AudioSystem, source: &AudioSourceComponent, position: Vec3<f32>, doppler: f32) -> VoiceParams {
	VoiceParams {
		volume: source.volume,
		pitch: source.pitch * doppler,
		looping: source.looping,
		spatial: source.spatial,
		position,
		min_distance: source.min_distance,
		max_distance: source.max_distance,
		attenuation: source.attenuation,
		bus: audio
			.bus_index(&source.bus)
			.or_else(|| audio.bus_index(MASTER_BUS))
			.unwrap_or(0),
	}
	.sanitized()
}


#[cfg(test)]
mod tests {
	use mochi_audio::{BusLayout, Mixer};
	use mochi_scene::AudioListenerComponent;
	use super::*;

	struct Rig {
		sync: AudioSync,
		audio: AudioSystem,
		mixer: Mixer,
		scene: Scene,
		assets: AssetManager,
		config: ProjectConfig,
	}

	impl Rig {
		fn new() -> Self {
			let (audio, mixer) = AudioSystem::headless(48_000, 2, BusLayout::default());
			let mut sync = AudioSync::default();
			sync.clips.clips.insert("short.wav".into(), Arc::new(AudioClip::new(48_000, 1, vec![0.5; 32])));
			sync.clips.clips.insert("loop.wav".into(), Arc::new(AudioClip::new(48_000, 1, vec![0.5; 4800])));
			Self {
				sync,
				audio,
				mixer,
				scene: Scene::new(),
				assets: AssetManager::from_dir(std::env::temp_dir().join("mochi_audio_sync_test")),
				config: ProjectConfig::default(),
			}
		}

		fn frame(&mut self) {
			self.sync
				.update(&mut self.audio, &mut self.scene, &self.assets, &self.config, 1.0 / 60.0);
			self.audio.update();
			let mut buf = vec![0.0f32; 256];
			self.mixer.process(&mut buf, 128);
			self.audio.update();
		}

		fn source(&self, e: Entity) -> AudioSourceComponent {
			(*self.scene.world().get::<&AudioSourceComponent>(e).unwrap()).clone()
		}
	}

	fn source(clip: &str, looping: bool, autoplay: bool) -> (TransformComponent, AudioSourceComponent) {
		(
			TransformComponent::default(),
			AudioSourceComponent {
				looping,
				autoplay,
				..AudioSourceComponent::new(clip)
			},
		)
	}

	#[test]
	fn autoplay_starts_once_and_finished_clips_release_their_voice() {
		let mut rig = Rig::new();
		let e = rig.scene.world_mut().spawn(source("short.wav", false, true));
		rig.frame();
		assert!(rig.source(e).autoplayed);
		rig.frame();
		let s = rig.source(e);
		assert!(!s.playing && s.voice.is_none(), "32-frame clip must be finished");
		rig.frame();
		assert!(rig.source(e).voice.is_none(), "autoplay must not retrigger");
	}

	#[test]
	fn requests_and_despawn_control_the_voice() {
		let mut rig = Rig::new();
		let e = rig.scene.world_mut().spawn(source("loop.wav", true, false));
		rig.frame();
		assert!(rig.source(e).voice.is_none());

		rig.scene.world().get::<&mut AudioSourceComponent>(e).unwrap().play();
		rig.frame();
		let h = rig.source(e).voice.expect("play request starts a voice");
		assert_eq!(rig.mixer.voice_count(), 1);

		rig.scene.world().get::<&mut AudioSourceComponent>(e).unwrap().pause();
		rig.frame();
		assert_eq!(rig.audio.voice_state(h), VoiceState::Paused);

		rig.scene.world().get::<&mut AudioSourceComponent>(e).unwrap().resume();
		rig.frame();
		assert_eq!(rig.audio.voice_state(h), VoiceState::Playing);

		rig.scene.world_mut().despawn(e).unwrap();
		rig.frame();
		assert_eq!(rig.audio.voice_state(h), VoiceState::Stopped);
		assert_eq!(rig.mixer.voice_count(), 0);
	}

	#[test]
	fn missing_clip_is_reported_once_and_stays_silent() {
		let mut rig = Rig::new();
		let e = rig.scene.world_mut().spawn(source("does/not/exist.wav", true, true));
		rig.frame();
		rig.frame();
		assert!(rig.source(e).voice.is_none());
		assert!(rig.sync.clips.failed.contains("does/not/exist.wav"));
	}

	#[test]
	fn source_follows_entity_and_bus_falls_back_to_master() {
		let mut rig = Rig::new();
		let (tf, mut src) = source("loop.wav", true, true);
		src.bus = "NoSuchBus".into();
		let e = rig.scene.world_mut().spawn((tf, src));
		rig.frame();
		let h = rig.source(e).voice.unwrap();
		assert_eq!(rig.audio.voice_params(h).unwrap().bus, 0);

		rig.scene.world().get::<&mut TransformComponent>(e).unwrap().translation = Vec3::new(3.0, 0.0, 0.0);
		rig.frame();
		assert_eq!(rig.audio.voice_params(h).unwrap().position, Vec3::new(3.0, 0.0, 0.0));
	}

	#[test]
	fn active_listener_component_wins_over_camera() {
		let mut rig = Rig::new();
		let listener_pos = Vec3::new(0.0, 5.0, 0.0);
		rig.scene.world_mut().spawn((
			AudioListenerComponent::default(),
			GlobalTransformComponent::from_transform(&mochi_math::Transform {
				translation: listener_pos,
				..Default::default()
			}),
		));
		rig.scene.world_mut().spawn((
			CameraComponent::default(),
			GlobalTransformComponent::default(),
		));
		let pose = rig.sync.listener_pose(&rig.scene, 1.0 / 60.0).unwrap();
		assert_eq!(pose.position, listener_pos);
	}

	fn write_wav(path: &std::path::Path, frames: usize) {
		let data_len = (frames * 2) as u32;
		let mut out = Vec::new();
		out.extend_from_slice(b"RIFF");
		out.extend_from_slice(&(36 + data_len).to_le_bytes());
		out.extend_from_slice(b"WAVEfmt ");
		for v in [16u32.to_le_bytes().as_slice(), &1u16.to_le_bytes(), &1u16.to_le_bytes(), &48_000u32.to_le_bytes()] {
			out.extend_from_slice(v);
		}
		out.extend_from_slice(&96_000u32.to_le_bytes());
		out.extend_from_slice(&2u16.to_le_bytes());
		out.extend_from_slice(&16u16.to_le_bytes());
		out.extend_from_slice(b"data");
		out.extend_from_slice(&data_len.to_le_bytes());
		for _ in 0..frames {
			out.extend_from_slice(&16384i16.to_le_bytes());
		}
		std::fs::write(path, out).unwrap();
	}

	#[test]
	fn streamed_sources_and_music_play_from_disk() {
		let dir = std::env::temp_dir().join(format!("mochi_sync_stream_{}", std::process::id()));
		std::fs::create_dir_all(dir.join("music")).unwrap();
		write_wav(&dir.join("music/theme.wav"), 960);

		let mut rig = Rig::new();
		rig.config.root_dir = dir.clone();
		let (tf, mut src) = source("music/theme.wav", false, true);
		src.stream = true;
		src.spatial = false;
		let e = rig.scene.world_mut().spawn((tf, src));

		rig.frame();
		let h = rig.source(e).voice.expect("stream voice started");
		let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
		while rig.audio.voice_state(h) != VoiceState::Stopped && std::time::Instant::now() < deadline {
			rig.frame();
			std::thread::sleep(std::time::Duration::from_micros(200));
		}
		assert_eq!(rig.audio.voice_state(h), VoiceState::Stopped, "960-frame stream should finish");
		assert!(!rig.sync.clips.clips.contains_key("music/theme.wav"), "streams must not populate the decoded clip cache");

		let request = |stream| mochi_script::api::SoundPlayRequest {
			path: "music/theme.wav".into(),
			volume: 1.0,
			position: None,
			bus: Some("Music".into()),
			stream,
			looping: true,
		};
		rig.sync
			.play_requested_sounds(&mut rig.audio, &rig.assets, &rig.config, vec![request(true), request(false)]);
		assert_eq!(rig.sync.music.len(), 1, "only the streamed request is music");
		assert_eq!(rig.audio.voice_count(), 2);
		rig.sync.stop_music(&mut rig.audio);
		assert_eq!(rig.audio.voice_count(), 1);
		let _ = std::fs::remove_dir_all(dir);
	}

	#[test]
	fn doppler_raises_pitch_when_approaching() {
		let listener = ListenerPose {
			position: Vec3::ZERO,
			forward: Vec3::new(0.0, 0.0, -1.0),
			up: Vec3::UP,
			velocity: Vec3::ZERO,
		};
		let pos = Vec3::new(0.0, 0.0, -50.0);
		let toward = Vec3::new(0.0, 0.0, 30.0);
		assert!(doppler_factor(pos, toward, &listener, 1.0) > 1.05);
		assert!(doppler_factor(pos, -toward, &listener, 1.0) < 0.95);
		assert_eq!(doppler_factor(pos, toward, &listener, 0.0), 1.0);
		assert_eq!(velocity(Some(Vec3::ZERO), Vec3::new(1000.0, 0.0, 0.0), 1.0 / 60.0), Vec3::ZERO, "teleports are ignored");
	}
}
