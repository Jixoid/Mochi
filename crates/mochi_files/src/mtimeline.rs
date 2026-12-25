// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! Timelines (`.mtimeline.ron` source, `.mtimeline` cooked): component fields, sounds and events over time.


use mochi_math::Ease;
use serde::{Deserialize, Serialize};

use crate::MTIMELINE_MAGIC;
use crate::asset_path::{AssetKind, cooked_path};
use crate::container::{AssetFileError, Blob, Loaded};


const FORMAT_VERSION: u16 = 1;

/// The [`TimelineTrack::component`] that switches the entity itself on and off, with `Bool` keys and no field.
pub const ACTIVE: &str = "Active";

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct Timeline {
	/// In seconds.
	pub duration: f32,
	pub tracks: Vec<TimelineTrack>,
	/// Named moments for scripts.
	pub events: Vec<TimelineEvent>,
	pub sounds: Vec<TimelineSound>,
}

impl Default for Timeline {
	fn default() -> Self {
		Self { duration: 2.0, tracks: Vec::new(), events: Vec::new(), sounds: Vec::new() }
	}
}

/// The keys of one field of one component.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct TimelineTrack {
	/// Names from the entity that plays the timeline down to a child, such as `Door/Handle`. Empty is the entity itself,
	/// and with a `/` in front the names begin at the top of the scene.
	pub target: String,
	/// The name of the component, or [`ACTIVE`].
	pub component: String,
	/// The path of the field, such as `translation` or `material.friction`.
	pub field: String,
	/// In the order of their times.
	pub keys: Vec<TimelineKey>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct TimelineKey {
	pub time: f32,
	pub value: TimelineValue,
	/// The way to the next key.
	#[serde(default)]
	pub ease: KeyEase,
}

/// Rotations are a `Vec3` of degrees around X, Y and Z, so that they can turn all the way around.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum TimelineValue {
	Bool(bool),
	Number(f32),
	Vec2(f32, f32),
	Vec3(f32, f32, f32),
	Vec4(f32, f32, f32, f32),
	/// Texts, files and choices. They change at the key.
	Text(String),
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub enum KeyEase {
	#[default]
	Linear,
	/// Stays until the next key.
	Hold,
	/// The name of an [`Ease`], such as `InOutSine`.
	Ease(String),
	/// The two handles of a curve from (0, 0) to (1, 1): x1, y1, x2, y2. The x are from 0 to 1.
	Curve(f32, f32, f32, f32),
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct TimelineEvent {
	pub time: f32,
	pub name: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct TimelineSound {
	pub time: f32,
	pub path: String,
	#[serde(default = "one")]
	pub volume: f32,
	/// Heard from where the entity is, not everywhere.
	#[serde(default)]
	pub spatial: bool,
}

fn one() -> f32 {
	1.0
}

impl TimelineValue {
	pub fn numbers(&self) -> Option<([f32; 4], usize)> {
		Some(match *self {
			Self::Number(x) => ([x, 0.0, 0.0, 0.0], 1),
			Self::Vec2(x, y) => ([x, y, 0.0, 0.0], 2),
			Self::Vec3(x, y, z) => ([x, y, z, 0.0], 3),
			Self::Vec4(x, y, z, w) => ([x, y, z, w], 4),
			Self::Bool(_) | Self::Text(_) => return None,
		})
	}

	/// `count` is from 1 to 4.
	pub fn from_numbers([x, y, z, w]: [f32; 4], count: usize) -> Self {
		match count {
			1 => Self::Number(x),
			2 => Self::Vec2(x, y),
			3 => Self::Vec3(x, y, z),
			_ => Self::Vec4(x, y, z, w),
		}
	}
}

impl KeyEase {
	/// How much of the way is done when `t` of the time is over.
	pub fn apply(&self, t: f32) -> f32 {
		match self {
			Self::Linear => t,
			Self::Hold => 0.0,
			Self::Ease(name) => Ease::from_name(name).unwrap_or_default().apply(t),
			Self::Curve(x1, y1, x2, y2) => {
				let at = |a: f32, b: f32, s: f32| 3.0 * (1.0 - s) * (1.0 - s) * s * a + 3.0 * (1.0 - s) * s * s * b + s * s * s;
				let (mut low, mut high) = (0.0f32, 1.0f32);
				for _ in 0..20 {
					let middle = (low + high) * 0.5;
					if at(*x1, *x2, middle) < t { low = middle } else { high = middle }
				}
				at(*y1, *y2, (low + high) * 0.5)
			}
		}
	}
}

impl TimelineTrack {
	/// The value at `time`: that of the first key before it, and of the last key after it.
	pub fn sample(&self, time: f32) -> Option<TimelineValue> {
		let next = self.keys.partition_point(|k| k.time <= time);
		let Some(key) = next.checked_sub(1).map(|i| &self.keys[i]) else { return self.keys.first().map(|k| k.value.clone()) };
		let Some(to) = self.keys.get(next) else { return Some(key.value.clone()) };
		let (Some((a, count)), Some((b, _))) = (key.value.numbers(), to.value.numbers()) else { return Some(key.value.clone()) };
		let t = key.ease.apply((time - key.time) / (to.time - key.time).max(1e-6));
		Some(TimelineValue::from_numbers(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t), count))
	}

	/// Puts a key at `time`, in place of one that is there. The new key goes on like the one before it.
	pub fn set_key(&mut self, time: f32, value: TimelineValue) -> usize {
		if let Some(i) = self.keys.iter().position(|k| (k.time - time).abs() < 1e-3) {
			self.keys[i].value = value;
			return i;
		}
		let at = self.keys.partition_point(|k| k.time < time);
		let ease = at.checked_sub(1).map(|i| self.keys[i].ease.clone()).unwrap_or_default();
		self.keys.insert(at, TimelineKey { time, value, ease });
		at
	}
}

impl Timeline {
	pub fn validate(&self) -> Result<(), String> {
		if !(self.duration.is_finite() && self.duration > 0.0) {
			return Err("the duration must be more than 0".into());
		}
		let in_time = |time: f32, what: &str| match time.is_finite() && time >= 0.0 && time <= self.duration + 1e-3 {
			true => Ok(()),
			false => Err(format!("{what} at {time} s is outside of the {} s", self.duration)),
		};
		for (i, track) in self.tracks.iter().enumerate() {
			let name = format!("track '{} {}.{}'", track.target, track.component, track.field);
			if track.component.is_empty() || (track.field.is_empty() != (track.component == ACTIVE)) {
				return Err(format!("{name} needs a component and a field"));
			}
			if self.tracks[..i].iter().any(|t| (&t.target, &t.component, &t.field) == (&track.target, &track.component, &track.field)) {
				return Err(format!("{name} is there twice"));
			}
			for key in &track.keys {
				in_time(key.time, &format!("a key of {name}"))?;
				if track.component == ACTIVE && !matches!(key.value, TimelineValue::Bool(_)) {
					return Err(format!("{name} needs Bool keys"));
				}
				match &key.ease {
					KeyEase::Ease(ease) if Ease::from_name(ease).is_none() => return Err(format!("{name}: no ease is named '{ease}'")),
					KeyEase::Curve(x1, _, x2, _) if ![x1, x2].iter().all(|x| (0.0..=1.0).contains(*x)) => {
						return Err(format!("{name}: the x of a curve are from 0 to 1"));
					}
					_ => {}
				}
			}
			if track.keys.windows(2).any(|k| k[0].time > k[1].time) {
				return Err(format!("the keys of {name} are not in order"));
			}
			if track.keys.windows(2).any(|k| std::mem::discriminant(&k[0].value) != std::mem::discriminant(&k[1].value)) {
				return Err(format!("the keys of {name} have different kinds of values"));
			}
		}
		self.events.iter().try_for_each(|e| in_time(e.time, &format!("event '{}'", e.name)))?;
		self.sounds.iter().try_for_each(|s| in_time(s.time, &format!("sound '{}'", s.path)))
	}

	/// The project files that it plays or puts into fields.
	pub fn files(&self) -> Vec<&str> {
		let texts = self.tracks.iter().flat_map(|t| &t.keys).filter_map(|k| match &k.value {
			TimelineValue::Text(text) if AssetKind::of(text).is_some() => Some(text.as_str()),
			_ => None,
		});
		texts.chain(self.sounds.iter().map(|s| s.path.as_str())).filter(|p| !p.is_empty()).collect()
	}

	pub fn cooked_files(&self) -> Vec<String> {
		self.files().into_iter().map(cooked_path).collect()
	}

	pub fn to_bytes(&self) -> Vec<u8> {
		Blob::default().save(&MTIMELINE_MAGIC, FORMAT_VERSION, 0, self)
	}

	pub fn from_bytes(bytes: &[u8]) -> Result<Self, AssetFileError> {
		Ok(Loaded::<Self>::load(bytes, &MTIMELINE_MAGIC, FORMAT_VERSION)?.meta)
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	fn track(ease: KeyEase) -> TimelineTrack {
		let key = |time, x, ease| TimelineKey { time, value: TimelineValue::Number(x), ease };
		TimelineTrack { component: "Camera".into(), field: "fov_deg".into(), keys: vec![key(1.0, 10.0, ease), key(3.0, 20.0, KeyEase::Linear)], ..Default::default() }
	}

	fn at(track: &TimelineTrack, time: f32) -> f32 {
		track.sample(time).unwrap().numbers().unwrap().0[0]
	}

	#[test]
	fn values_go_from_key_to_key() {
		let linear = track(KeyEase::Linear);
		assert_eq!([0.0, 1.0, 2.0, 3.0, 9.0].map(|t| at(&linear, t)), [10.0, 10.0, 15.0, 20.0, 20.0]);
		assert_eq!(at(&track(KeyEase::Hold), 2.9), 10.0);
		assert!(at(&track(KeyEase::Ease("InQuad".into())), 2.0) < 13.0);
		assert!((at(&track(KeyEase::Curve(0.42, 0.0, 0.58, 1.0)), 2.0) - 15.0).abs() < 0.01);
		assert!(at(&track(KeyEase::Curve(0.0, 0.8, 0.2, 1.0)), 1.5) > 16.0);
		assert_eq!(TimelineTrack::default().sample(1.0), None);
	}

	#[test]
	fn a_new_key_takes_its_place() {
		let mut t = track(KeyEase::Hold);
		assert_eq!(t.set_key(2.0, TimelineValue::Number(5.0)), 1);
		assert_eq!(t.set_key(1.0004, TimelineValue::Number(6.0)), 0);
		assert_eq!(t.keys.iter().map(|k| k.time).collect::<Vec<_>>(), [1.0, 2.0, 3.0]);
		assert_eq!((t.keys[1].ease.clone(), at(&t, 1.5)), (KeyEase::Hold, 6.0));
	}

	#[test]
	fn mistakes_are_found() {
		let good = Timeline { duration: 3.0, tracks: vec![track(KeyEase::Linear)], ..Default::default() };
		good.validate().unwrap();
		assert_eq!(Timeline::from_bytes(&good.to_bytes()).unwrap(), good);
		let wrong = |change: fn(&mut Timeline)| {
			let mut t = good.clone();
			change(&mut t);
			t.validate().unwrap_err()
		};
		assert!(wrong(|t| t.duration = 2.0).contains("outside"));
		assert!(wrong(|t| t.tracks.push(t.tracks[0].clone())).contains("twice"));
		assert!(wrong(|t| t.tracks[0].keys.swap(0, 1)).contains("order"));
		assert!(wrong(|t| t.tracks[0].keys[0].ease = KeyEase::Ease("Fast".into())).contains("Fast"));
		assert!(wrong(|t| t.tracks[0].keys[0].value = TimelineValue::Bool(true)).contains("kinds"));
		assert!(wrong(|t| t.tracks[0].component = ACTIVE.into()).contains("needs"));
	}
}
