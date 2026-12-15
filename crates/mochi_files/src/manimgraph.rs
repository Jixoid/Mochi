// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashSet;
use std::fmt;
use serde::{Deserialize, Serialize};
use crate::{MAGIC, MANIMGRAPH_MAGIC};


const FORMAT_VERSION: u16 = 1;
const HEADER_LEN: usize = 34;

/// Name of the "any state" transition source.
pub const ANY_STATE: &str = "*";


/// Animation state machine asset (`.manimgraph.ron` source, `.manimgraph` cooked).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(rename = "AnimGraph")]
pub struct AnimGraphDesc {
	#[serde(default)]
	pub parameters: Vec<AnimParamDesc>,
	pub layers: Vec<AnimLayerDesc>,
	/// Named moments on clips, reported to scripts when playback crosses them.
	#[serde(default)]
	pub events: Vec<AnimEventDesc>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AnimParamDesc {
	pub name: String,
	pub kind: AnimParamKind,
}

/// Parameter type with its default value.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum AnimParamKind {
	Float(f32),
	Int(i32),
	Bool(bool),
	/// Set by scripts, cleared when a transition consumes it.
	Trigger,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AnimLayerBlend {
	#[default]
	Override,
	/// Added on top of the layers below, relative to the bind pose.
	Additive,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AnimLayerDesc {
	pub name: String,
	#[serde(default = "one")]
	pub weight: f32,
	#[serde(default)]
	pub blend: AnimLayerBlend,
	/// Bones this layer affects; empty = all.
	#[serde(default)]
	pub mask: Vec<String>,
	/// Whether masked bones include their descendants.
	#[serde(default = "yes")]
	pub mask_children: bool,
	/// Entry state; empty = the first state.
	#[serde(default)]
	pub entry: String,
	pub states: Vec<AnimStateDesc>,
	#[serde(default)]
	pub transitions: Vec<AnimTransitionDesc>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AnimStateDesc {
	pub name: String,
	pub motion: AnimMotionDesc,
	#[serde(default = "one")]
	pub speed: f32,
	#[serde(default = "yes")]
	pub looping: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum AnimMotionDesc {
	Clip(String),
	/// Clips placed along one parameter, `(clip, threshold)`.
	Blend1D { param: String, clips: Vec<(String, f32)> },
	/// Clips placed on a plane of two parameters, `(clip, x, y)`.
	Blend2D { x: String, y: String, clips: Vec<(String, f32, f32)> },
}

impl AnimMotionDesc {
	pub fn clip_names(&self) -> Vec<&str> {
		match self {
			Self::Clip(c) => vec![c.as_str()],
			Self::Blend1D { clips, .. } => clips.iter().map(|(c, _)| c.as_str()).collect(),
			Self::Blend2D { clips, .. } => clips.iter().map(|(c, _, _)| c.as_str()).collect(),
		}
	}

	fn params(&self) -> Vec<&str> {
		match self {
			Self::Clip(_) => Vec::new(),
			Self::Blend1D { param, .. } => vec![param.as_str()],
			Self::Blend2D { x, y, .. } => vec![x.as_str(), y.as_str()],
		}
	}
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AnimTransitionDesc {
	/// Source state name, or `"*"` for any state.
	pub from: String,
	pub to: String,
	/// All must hold. A transition without conditions waits for `exit_time` (default: end of the state).
	#[serde(default)]
	pub conditions: Vec<AnimConditionDesc>,
	/// Cross-fade length in seconds.
	#[serde(default = "default_fade")]
	pub duration: f32,
	/// Normalized source time that must be reached first (1.0 = one full play of the state).
	#[serde(default)]
	pub exit_time: Option<f32>,
	/// Whether other transitions may cut this one short.
	#[serde(default)]
	pub interruptible: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum AnimConditionDesc {
	Greater(String, f32),
	Less(String, f32),
	Equals(String, f32),
	NotEquals(String, f32),
	IsTrue(String),
	IsFalse(String),
	Trigger(String),
}

impl AnimConditionDesc {
	pub fn param(&self) -> &str {
		match self {
			Self::Greater(p, _) | Self::Less(p, _) | Self::Equals(p, _) | Self::NotEquals(p, _) => p,
			Self::IsTrue(p) | Self::IsFalse(p) | Self::Trigger(p) => p,
		}
	}
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AnimEventDesc {
	pub clip: String,
	/// Seconds into the clip.
	pub time: f32,
	pub name: String,
}

fn one() -> f32 {
	1.0
}
fn yes() -> bool {
	true
}
fn default_fade() -> f32 {
	0.2
}


#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnimGraphError {
	NoLayers,
	EmptyLayer(String),
	DuplicateParam(String),
	DuplicateState { layer: String, state: String },
	UnknownState { layer: String, state: String },
	UnknownParam(String),
	ParamKind { param: String, expected: &'static str },
	EmptyBlend { layer: String, state: String },
	Format(String),
}

impl fmt::Display for AnimGraphError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::NoLayers => write!(f, "animation graph has no layers"),
			Self::EmptyLayer(l) => write!(f, "layer '{l}' has no states"),
			Self::DuplicateParam(p) => write!(f, "parameter '{p}' is defined twice"),
			Self::DuplicateState { layer, state } => write!(f, "state '{state}' is defined twice in layer '{layer}'"),
			Self::UnknownState { layer, state } => write!(f, "unknown state '{state}' in layer '{layer}'"),
			Self::UnknownParam(p) => write!(f, "unknown parameter '{p}'"),
			Self::ParamKind { param, expected } => write!(f, "parameter '{param}' must be {expected}"),
			Self::EmptyBlend { layer, state } => write!(f, "blend state '{state}' in layer '{layer}' has no clips"),
			Self::Format(e) => write!(f, "invalid .manimgraph: {e}"),
		}
	}
}

impl std::error::Error for AnimGraphError {}


impl AnimGraphDesc {
	pub fn param(&self, name: &str) -> Option<&AnimParamDesc> {
		self.parameters.iter().find(|p| p.name == name)
	}

	/// Checks names and references so the runtime can trust them.
	pub fn validate(&self) -> Result<(), AnimGraphError> {
		if self.layers.is_empty() {
			return Err(AnimGraphError::NoLayers);
		}
		let mut seen = HashSet::new();
		for p in &self.parameters {
			if !seen.insert(p.name.as_str()) {
				return Err(AnimGraphError::DuplicateParam(p.name.clone()));
			}
		}

		let numeric = |name: &str| -> Result<(), AnimGraphError> {
			match self.param(name).map(|p| p.kind) {
				None => Err(AnimGraphError::UnknownParam(name.to_string())),
				Some(AnimParamKind::Float(_) | AnimParamKind::Int(_)) => Ok(()),
				Some(_) => Err(AnimGraphError::ParamKind {
					param: name.to_string(),
					expected: "a Float or Int",
				}),
			}
		};

		for layer in &self.layers {
			if layer.states.is_empty() {
				return Err(AnimGraphError::EmptyLayer(layer.name.clone()));
			}
			let mut names = HashSet::new();
			for s in &layer.states {
				if !names.insert(s.name.as_str()) {
					return Err(AnimGraphError::DuplicateState {
						layer: layer.name.clone(),
						state: s.name.clone(),
					});
				}
				if s.motion.clip_names().is_empty() {
					return Err(AnimGraphError::EmptyBlend {
						layer: layer.name.clone(),
						state: s.name.clone(),
					});
				}
				for p in s.motion.params() {
					numeric(p)?;
				}
			}
			let state_exists = |name: &str| names.contains(name);
			let unknown = |state: &str| AnimGraphError::UnknownState {
				layer: layer.name.clone(),
				state: state.to_string(),
			};
			if !layer.entry.is_empty() && !state_exists(&layer.entry) {
				return Err(unknown(&layer.entry));
			}
			for t in &layer.transitions {
				if t.from != ANY_STATE && !state_exists(&t.from) {
					return Err(unknown(&t.from));
				}
				if !state_exists(&t.to) {
					return Err(unknown(&t.to));
				}
				for c in &t.conditions {
					match c {
						AnimConditionDesc::Greater(p, _)
						| AnimConditionDesc::Less(p, _)
						| AnimConditionDesc::Equals(p, _)
						| AnimConditionDesc::NotEquals(p, _) => numeric(p)?,
						AnimConditionDesc::IsTrue(p) | AnimConditionDesc::IsFalse(p) => match self.param(p).map(|d| d.kind) {
							Some(AnimParamKind::Bool(_)) => {}
							None => return Err(AnimGraphError::UnknownParam(p.clone())),
							Some(_) => {
								return Err(AnimGraphError::ParamKind {
									param: p.clone(),
									expected: "a Bool",
								});
							}
						},
						AnimConditionDesc::Trigger(p) => match self.param(p).map(|d| d.kind) {
							Some(AnimParamKind::Trigger) => {}
							None => return Err(AnimGraphError::UnknownParam(p.clone())),
							Some(_) => {
								return Err(AnimGraphError::ParamKind {
									param: p.clone(),
									expected: "a Trigger",
								});
							}
						},
					}
				}
			}
		}
		Ok(())
	}

	#[cfg(feature = "raw")]
	pub fn from_ron_str(src: &str) -> Result<Self, AnimGraphError> {
		let desc: Self = ron::from_str(src).map_err(|e| AnimGraphError::Format(e.to_string()))?;
		desc.validate()?;
		Ok(desc)
	}

	/// Cooked `.manimgraph` bytes.
	pub fn to_bytes(&self) -> Vec<u8> {
		let payload = postcard::to_stdvec(self).expect("failed to serialize AnimGraphDesc");
		let mut out = Vec::with_capacity(HEADER_LEN + payload.len());
		out.extend_from_slice(&MAGIC);
		out.extend_from_slice(&MANIMGRAPH_MAGIC);
		out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
		out.extend_from_slice(&payload);
		out
	}

	pub fn from_bytes(bytes: &[u8]) -> Result<Self, AnimGraphError> {
		if bytes.len() < HEADER_LEN || bytes[0..10] != MAGIC || bytes[10..32] != MANIMGRAPH_MAGIC {
			return Err(AnimGraphError::Format("not a .manimgraph file".into()));
		}
		let version = u16::from_le_bytes([bytes[32], bytes[33]]);
		if version != FORMAT_VERSION {
			return Err(AnimGraphError::Format(format!("format version {version}, expected {FORMAT_VERSION}")));
		}
		let desc: Self = postcard::from_bytes(&bytes[HEADER_LEN..]).map_err(|e| AnimGraphError::Format(e.to_string()))?;
		desc.validate()?;
		Ok(desc)
	}
}
