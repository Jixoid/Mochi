// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::sync::Arc;
use mochi_except::*;
use mochi_files::manimgraph::{
	ANY_STATE, AnimConditionDesc, AnimGraphDesc, AnimGraphError, AnimLayerBlend, AnimMotionDesc, AnimParamKind,
};
use mochi_ecs::Component;
use mochi_math::Mat4x4;
use crate::Skeleton;
use crate::player::event_crossed;
use crate::{BoneMask, Pose, SkeletonRig, write_skin_matrices};


// ---------------------------------------------------------------------------
// Resolved graph (shared, immutable)

enum Motion {
	Clip(usize),
	/// Points sorted by threshold.
	Blend1D { param: usize, points: Vec<(usize, f32)> },
	Blend2D { x: usize, y: usize, points: Vec<(usize, [f32; 2])>, triangles: Vec<[usize; 3]> },
}

struct StateDef {
	name: String,
	motion: Motion,
	speed: f32,
	looping: bool,
}

enum Condition {
	Greater(usize, f32),
	Less(usize, f32),
	Equals(usize, f32),
	NotEquals(usize, f32),
	IsTrue(usize),
	IsFalse(usize),
	Trigger(usize),
}

struct TransitionDef {
	from: Option<usize>,
	to: usize,
	conditions: Vec<Condition>,
	duration: f32,
	exit_time: Option<f32>,
	interruptible: bool,
}

struct LayerDef {
	name: String,
	weight: f32,
	blend: AnimLayerBlend,
	mask: Vec<String>,
	mask_children: bool,
	entry: usize,
	states: Vec<StateDef>,
	transitions: Vec<TransitionDef>,
}

struct EventDef {
	clip: usize,
	time: f32,
	name: String,
}

/// A validated animation graph with names resolved to indices. Rig-independent; shared by animators.
pub struct AnimGraph {
	params: Vec<(String, AnimParamKind)>,
	param_index: HashMap<String, usize>,
	clip_names: Vec<String>,
	layers: Vec<LayerDef>,
	events: Vec<EventDef>,
}

impl AnimGraph {
	pub fn new(desc: &AnimGraphDesc) -> Result<Self, AnimGraphError> {
		desc.validate()?;
		let params: Vec<(String, AnimParamKind)> = desc.parameters.iter().map(|p| (p.name.clone(), p.kind)).collect();
		let param_index: HashMap<String, usize> = params.iter().enumerate().map(|(i, (n, _))| (n.clone(), i)).collect();
		let mut clip_names: Vec<String> = Vec::new();
		let mut clip = |name: &str| match clip_names.iter().position(|c| c == name) {
			Some(i) => i,
			None => {
				clip_names.push(name.to_string());
				clip_names.len() - 1
			}
		};
		let param = |name: &str| param_index[name];

		let mut layers = Vec::with_capacity(desc.layers.len());
		for l in &desc.layers {
			let state_index = |name: &str| l.states.iter().position(|s| s.name == name).expect("validated state");
			let states = l
				.states
				.iter()
				.map(|s| StateDef {
					name: s.name.clone(),
					speed: s.speed,
					looping: s.looping,
					motion: match &s.motion {
						AnimMotionDesc::Clip(c) => Motion::Clip(clip(c)),
						AnimMotionDesc::Blend1D { param: p, clips } => {
							let mut points: Vec<(usize, f32)> = clips.iter().map(|(c, t)| (clip(c), *t)).collect();
							points.sort_by(|a, b| a.1.total_cmp(&b.1));
							Motion::Blend1D { param: param(p), points }
						}
						AnimMotionDesc::Blend2D { x, y, clips } => {
							let mut points: Vec<(usize, [f32; 2])> = Vec::new();
							for (c, px, py) in clips {
								if points.iter().all(|(_, q)| (q[0] - px).abs() + (q[1] - py).abs() > 1e-6) {
									points.push((clip(c), [*px, *py]));
								}
							}
							let coords: Vec<[f32; 2]> = points.iter().map(|(_, p)| *p).collect();
							Motion::Blend2D {
								x: param(x),
								y: param(y),
								triangles: triangulate(&coords),
								points,
							}
						}
					},
				})
				.collect();
			let transitions = l
				.transitions
				.iter()
				.map(|t| TransitionDef {
					from: (t.from != ANY_STATE).then(|| state_index(&t.from)),
					to: state_index(&t.to),
					conditions: t
						.conditions
						.iter()
						.map(|c| match c {
							AnimConditionDesc::Greater(p, v) => Condition::Greater(param(p), *v),
							AnimConditionDesc::Less(p, v) => Condition::Less(param(p), *v),
							AnimConditionDesc::Equals(p, v) => Condition::Equals(param(p), *v),
							AnimConditionDesc::NotEquals(p, v) => Condition::NotEquals(param(p), *v),
							AnimConditionDesc::IsTrue(p) => Condition::IsTrue(param(p)),
							AnimConditionDesc::IsFalse(p) => Condition::IsFalse(param(p)),
							AnimConditionDesc::Trigger(p) => Condition::Trigger(param(p)),
						})
						.collect(),
					duration: t.duration.max(0.0),
					exit_time: t.exit_time.or(t.conditions.is_empty().then_some(1.0)),
					interruptible: t.interruptible,
				})
				.collect();
			layers.push(LayerDef {
				name: l.name.clone(),
				weight: l.weight.clamp(0.0, 1.0),
				blend: l.blend,
				mask: l.mask.clone(),
				mask_children: l.mask_children,
				entry: if l.entry.is_empty() { 0 } else { state_index(&l.entry) },
				states,
				transitions,
			});
		}
		let events = desc
			.events
			.iter()
			.map(|e| EventDef {
				clip: clip(&e.clip),
				time: e.time,
				name: e.name.clone(),
			})
			.collect();

		Ok(Self {
			params,
			param_index,
			clip_names,
			layers,
			events,
		})
	}

	pub fn layer_count(&self) -> usize {
		self.layers.len()
	}

	pub fn layer_index(&self, name: &str) -> Option<usize> {
		self.layers.iter().position(|l| l.name == name)
	}

	pub fn param_names(&self) -> impl Iterator<Item = &str> {
		self.params.iter().map(|(n, _)| n.as_str())
	}
}


// ---------------------------------------------------------------------------
// Per-entity runtime

#[derive(Copy, Clone, Debug, PartialEq)]
struct StateTime {
	state: usize,
	/// Normalized time, unwrapped (2.5 = two and a half plays).
	ntime: f32,
}

#[derive(Copy, Clone, Debug)]
struct Fade {
	from: StateTime,
	elapsed: f32,
	duration: f32,
	interruptible: bool,
}

#[derive(Clone)]
struct LayerRuntime {
	weight: f32,
	current: StateTime,
	fade: Option<Fade>,
	mask: Option<BoneMask>,
}

/// Plays an animation graph on the entity's skinned meshes, taking precedence over their `AnimationPlayer`. The asset
/// manager loads the graph and adds an [`AnimatorState`] to every skinned mesh of the entity.
#[derive(Component, Clone, Debug, Default, PartialEq)]
#[component(category = "Animation")]
pub struct Animator {
	#[reflect(asset = "animgraph")]
	pub graph: String,
}

/// Drives a skinned mesh from an [`AnimGraph`]: the runtime side of an [`Animator`].
#[derive(Clone)]
pub struct AnimatorState {
	graph: Arc<AnimGraph>,
	rig: Arc<SkeletonRig>,
	skin_index: usize,
	/// Graph clip reference -> rig clip index.
	clip_map: Vec<Option<usize>>,
	params: Vec<f32>,
	layers: Vec<LayerRuntime>,
	fired_events: Vec<String>,
	// Scratch, reused every evaluation.
	bind: Pose,
	result: Pose,
	layer_pose: Pose,
	fade_pose: Pose,
	tmp_pose: Pose,
	weights: Vec<(usize, f32)>,
	globals: Vec<Mat4x4<f32>>,
}

impl AnimatorState {
	pub fn new(graph: Arc<AnimGraph>, rig: Arc<SkeletonRig>, skin_index: usize) -> Self {
		let clip_map: Vec<Option<usize>> = graph
			.clip_names
			.iter()
			.map(|name| {
				let idx = rig.find_clip(name);
				if idx.is_none() {
					mochi_warn!("Animation graph clip '{name}' not found in rig; it plays the bind pose");
				}
				idx
			})
			.collect();
		let params = graph
			.params
			.iter()
			.map(|(_, k)| match *k {
				AnimParamKind::Float(v) => v,
				AnimParamKind::Int(v) => v as f32,
				AnimParamKind::Bool(v) => f32::from(u8::from(v)),
				AnimParamKind::Trigger => 0.0,
			})
			.collect();
		let layers = graph
			.layers
			.iter()
			.map(|l| LayerRuntime {
				weight: l.weight,
				current: StateTime {
					state: l.entry,
					ntime: 0.0,
				},
				fade: None,
				mask: (!l.mask.is_empty()).then(|| {
					let names: Vec<&str> = l.mask.iter().map(String::as_str).collect();
					BoneMask::from_bones(&rig, &names, l.mask_children)
				}),
			})
			.collect();
		Self {
			bind: Pose::bind(&rig),
			graph,
			rig,
			skin_index,
			clip_map,
			params,
			layers,
			fired_events: Vec::new(),
			result: Pose::default(),
			layer_pose: Pose::default(),
			fade_pose: Pose::default(),
			tmp_pose: Pose::default(),
			weights: Vec::new(),
			globals: Vec::new(),
		}
	}

	pub fn graph(&self) -> &Arc<AnimGraph> {
		&self.graph
	}

	fn param_slot(&mut self, name: &str, ok: impl Fn(AnimParamKind) -> bool) -> Option<&mut f32> {
		let i = *self.graph.param_index.get(name)?;
		ok(self.graph.params[i].1).then(|| &mut self.params[i])
	}

	pub fn set_float(&mut self, name: &str, value: f32) -> bool {
		self.param_slot(name, |k| matches!(k, AnimParamKind::Float(_)))
			.map(|p| *p = value)
			.is_some()
	}

	pub fn set_int(&mut self, name: &str, value: i32) -> bool {
		self.param_slot(name, |k| matches!(k, AnimParamKind::Int(_)))
			.map(|p| *p = value as f32)
			.is_some()
	}

	pub fn set_bool(&mut self, name: &str, value: bool) -> bool {
		self.param_slot(name, |k| matches!(k, AnimParamKind::Bool(_)))
			.map(|p| *p = f32::from(u8::from(value)))
			.is_some()
	}

	/// Arms a trigger; it stays set until a transition consumes it.
	pub fn set_trigger(&mut self, name: &str) -> bool {
		self.param_slot(name, |k| matches!(k, AnimParamKind::Trigger))
			.map(|p| *p = 1.0)
			.is_some()
	}

	pub fn reset_trigger(&mut self, name: &str) -> bool {
		self.param_slot(name, |k| matches!(k, AnimParamKind::Trigger))
			.map(|p| *p = 0.0)
			.is_some()
	}

	/// Any parameter as a number (bools and triggers as 0/1).
	pub fn param(&self, name: &str) -> Option<f32> {
		self.graph.param_index.get(name).map(|&i| self.params[i])
	}

	pub fn current_state(&self, layer: usize) -> Option<&str> {
		let rt = self.layers.get(layer)?;
		Some(self.graph.layers[layer].states[rt.current.state].name.as_str())
	}

	pub fn is_in_state(&self, layer: usize, state: &str) -> bool {
		self.current_state(layer) == Some(state)
	}

	pub fn is_transitioning(&self, layer: usize) -> bool {
		self.layers.get(layer).is_some_and(|l| l.fade.is_some())
	}

	pub fn set_layer_weight(&mut self, layer: usize, weight: f32) -> bool {
		self.layers.get_mut(layer).map(|l| l.weight = weight.clamp(0.0, 1.0)).is_some()
	}

	pub fn layer_weight(&self, layer: usize) -> Option<f32> {
		self.layers.get(layer).map(|l| l.weight)
	}

	pub fn fired_events(&self) -> &[String] {
		&self.fired_events
	}

	pub fn event_fired(&self, name: &str) -> bool {
		self.fired_events.iter().any(|e| e == name)
	}

	pub fn pose(&self) -> &Pose {
		&self.result
	}

	pub fn evaluate(&mut self, dt: f32, skeleton: &mut Skeleton, ik: Option<&crate::ik::InverseKinematics>) {
		self.fired_events.clear();
		let graph = Arc::clone(&self.graph);
		let rig = Arc::clone(&self.rig);
		let Some(skin) = rig.skins.get(self.skin_index) else {
			return;
		};
		if rig.nodes.is_empty() {
			return;
		}

		self.result.copy_from(&self.bind);
		for (li, layer_def) in graph.layers.iter().enumerate() {
			self.step_layer(&graph, &rig, li, dt);

			let rt = &self.layers[li];
			let (weight, current, fade) = (rt.weight, rt.current, rt.fade);
			if weight <= 0.0 {
				continue;
			}
			let ctx = Sampler {
				graph: &graph,
				rig: &rig,
				clip_map: &self.clip_map,
				params: &self.params,
			};
			ctx.sample_state(li, current, &mut self.layer_pose, &mut self.tmp_pose, &mut self.weights);
			if let Some(f) = fade {
				ctx.sample_state(li, f.from, &mut self.fade_pose, &mut self.tmp_pose, &mut self.weights);
				let x = (f.elapsed / f.duration.max(1e-6)).clamp(0.0, 1.0);
				self.fade_pose.blend(&self.layer_pose, x * x * (3.0 - 2.0 * x));
				std::mem::swap(&mut self.layer_pose, &mut self.fade_pose);
			}

			let mask = self.layers[li].mask.as_ref();
			match layer_def.blend {
				AnimLayerBlend::Override => match mask {
					Some(m) => self.result.blend_masked(&self.layer_pose, weight, m),
					None => self.result.blend(&self.layer_pose, weight),
				},
				AnimLayerBlend::Additive => {
					self.layer_pose.make_additive(&self.bind);
					self.result.add_additive(&self.layer_pose, weight, mask);
				}
			}
		}

		self.result.compute_globals(&rig, &mut self.globals);
		if let Some(ik) = ik {
			crate::ik::apply_ik_constraints(
				&rig,
				&self.result.translations,
				&mut self.result.rotations,
				&self.result.scales,
				&mut self.globals,
				ik,
			);
		}
		write_skin_matrices(skin, &self.globals, skeleton);
	}

	/// Advances time, finishes fades, fires events, then takes at most one transition.
	fn step_layer(&mut self, graph: &AnimGraph, rig: &SkeletonRig, li: usize, dt: f32) {
		let layer_def = &graph.layers[li];
		let ctx = Sampler {
			graph,
			rig,
			clip_map: &self.clip_map,
			params: &self.params,
		};

		let rt = &mut self.layers[li];
		let before = rt.current;
		rt.current.ntime += ctx.ntime_step(li, rt.current.state, dt, &mut self.weights);
		if let Some(f) = &mut rt.fade {
			f.from.ntime += ctx.ntime_step(li, f.from.state, dt, &mut self.weights);
			f.elapsed += dt.max(0.0);
			if f.elapsed >= f.duration {
				rt.fade = None;
			}
		}
		let after = rt.current;

		if rt.weight > 0.0 {
			ctx.collect_events(li, before, after, &mut self.weights, &mut self.fired_events);
		}

		if rt.fade.is_some_and(|f| !f.interruptible) {
			return;
		}
		let chosen = layer_def.transitions.iter().find(|t| {
			let from_ok = match t.from {
				Some(s) => s == after.state,
				None => t.to != after.state,
			};
			from_ok && t.exit_time.is_none_or(|e| after.ntime >= e) && t.conditions.iter().all(|c| ctx.holds(c))
		});
		let Some(t) = chosen else {
			return;
		};
		for c in &t.conditions {
			if let Condition::Trigger(p) = c {
				self.params[*p] = 0.0;
			}
		}
		let rt = &mut self.layers[li];
		rt.fade = (t.duration > 0.0).then_some(Fade {
			from: rt.current,
			elapsed: 0.0,
			duration: t.duration,
			interruptible: t.interruptible,
		});
		rt.current = StateTime { state: t.to, ntime: 0.0 };
	}
}


/// Read-only view used for sampling and condition checks.
struct Sampler<'a> {
	graph: &'a AnimGraph,
	rig: &'a SkeletonRig,
	clip_map: &'a [Option<usize>],
	params: &'a [f32],
}

impl Sampler<'_> {
	fn holds(&self, c: &Condition) -> bool {
		let p = |i: usize| self.params[i];
		match *c {
			Condition::Greater(i, v) => p(i) > v,
			Condition::Less(i, v) => p(i) < v,
			Condition::Equals(i, v) => (p(i) - v).abs() < 1e-4,
			Condition::NotEquals(i, v) => (p(i) - v).abs() >= 1e-4,
			Condition::IsTrue(i) | Condition::Trigger(i) => p(i) > 0.5,
			Condition::IsFalse(i) => p(i) <= 0.5,
		}
	}

	fn clip_duration(&self, clip_ref: usize) -> f32 {
		self.clip_map[clip_ref]
			.and_then(|i| self.rig.clips.get(i))
			.map_or(1.0, |c| c.duration)
			.max(1e-3)
	}

	/// Fills `out` with `(clip_ref, weight)`, weights summing to 1.
	fn motion_weights(&self, motion: &Motion, out: &mut Vec<(usize, f32)>) {
		out.clear();
		match motion {
			Motion::Clip(c) => out.push((*c, 1.0)),
			Motion::Blend1D { param, points } => {
				let v = self.params[*param];
				let last = points.len() - 1;
				if v <= points[0].1 {
					out.push((points[0].0, 1.0));
				} else if v >= points[last].1 {
					out.push((points[last].0, 1.0));
				} else {
					let i = points.windows(2).position(|w| v >= w[0].1 && v <= w[1].1).unwrap_or(0);
					let (a, b) = (points[i], points[i + 1]);
					let k = (v - a.1) / (b.1 - a.1).max(1e-6);
					out.push((a.0, 1.0 - k));
					out.push((b.0, k));
				}
			}
			Motion::Blend2D { x, y, points, triangles } => {
				let p = [self.params[*x], self.params[*y]];
				blend2d_weights(p, points, triangles, out);
			}
		}
	}

	/// Normalized-time advance for `dt`; blend states use the weight-averaged clip length.
	fn ntime_step(&self, layer: usize, state: usize, dt: f32, weights: &mut Vec<(usize, f32)>) -> f32 {
		let s = &self.graph.layers[layer].states[state];
		self.motion_weights(&s.motion, weights);
		let duration: f32 = weights.iter().map(|&(c, w)| self.clip_duration(c) * w).sum();
		dt * s.speed / duration.max(1e-3)
	}

	fn clip_time(&self, clip_ref: usize, ntime: f32, looping: bool) -> f32 {
		let d = self.clip_duration(clip_ref);
		if looping { ntime.rem_euclid(1.0) * d } else { ntime.clamp(0.0, 1.0) * d }
	}

	fn sample_state(&self, layer: usize, st: StateTime, out: &mut Pose, tmp: &mut Pose, weights: &mut Vec<(usize, f32)>) {
		let s = &self.graph.layers[layer].states[st.state];
		self.motion_weights(&s.motion, weights);
		out.reset_to_bind(self.rig);
		let mut acc = 0.0;
		for &(clip_ref, w) in weights.iter() {
			if w <= 1e-4 {
				continue;
			}
			let Some(clip) = self.clip_map[clip_ref].and_then(|i| self.rig.clips.get(i)) else {
				continue;
			};
			let t = self.clip_time(clip_ref, st.ntime, s.looping);
			if acc == 0.0 {
				out.sample_clip(clip, t);
				acc = w;
			} else {
				tmp.reset_to_bind(self.rig);
				tmp.sample_clip(clip, t);
				acc += w;
				out.blend(tmp, w / acc);
			}
		}
	}

	/// Events of the state's dominant clip crossed between two times of the same state.
	fn collect_events(&self, layer: usize, before: StateTime, after: StateTime, weights: &mut Vec<(usize, f32)>, out: &mut Vec<String>) {
		if self.graph.events.is_empty() || before.state != after.state || after.ntime == before.ntime {
			return;
		}
		let s = &self.graph.layers[layer].states[after.state];
		self.motion_weights(&s.motion, weights);
		let Some(&(clip_ref, _)) = weights.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else {
			return;
		};
		let duration = self.clip_duration(clip_ref);
		let t0 = self.clip_time(clip_ref, before.ntime, s.looping);
		let raw = t0 + (after.ntime - before.ntime) * duration;
		for ev in self.graph.events.iter().filter(|e| e.clip == clip_ref) {
			if event_crossed(t0, raw, ev.time, duration, s.looping) && !out.contains(&ev.name) {
				out.push(ev.name.clone());
			}
		}
	}
}


// ---------------------------------------------------------------------------
// 2D blend space

fn blend2d_weights(p: [f32; 2], points: &[(usize, [f32; 2])], triangles: &[[usize; 3]], out: &mut Vec<(usize, f32)>) {
	if points.len() == 1 {
		out.push((points[0].0, 1.0));
		return;
	}
	for tri in triangles {
		let [a, b, c] = tri.map(|i| points[i].1);
		if let Some([wa, wb, wc]) = barycentric(p, a, b, c) {
			out.extend([(points[tri[0]].0, wa), (points[tri[1]].0, wb), (points[tri[2]].0, wc)]);
			return;
		}
	}
	// Outside the hull (or collinear points): blend along the closest edge.
	let mut edges: Vec<(usize, usize)> = triangles.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]).collect();
	if edges.is_empty() {
		for i in 0..points.len() {
			for j in i + 1..points.len() {
				edges.push((i, j));
			}
		}
	}
	let mut best = (f32::MAX, 0, 0, 0.0);
	for (i, j) in edges {
		let (a, b) = (points[i].1, points[j].1);
		let ab = [b[0] - a[0], b[1] - a[1]];
		let len2 = (ab[0] * ab[0] + ab[1] * ab[1]).max(1e-12);
		let k = (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / len2).clamp(0.0, 1.0);
		let q = [a[0] + ab[0] * k, a[1] + ab[1] * k];
		let d = (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2);
		if d < best.0 {
			best = (d, i, j, k);
		}
	}
	out.push((points[best.1].0, 1.0 - best.3));
	out.push((points[best.2].0, best.3));
}

fn barycentric(p: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> Option<[f32; 3]> {
	let det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
	if det.abs() < 1e-9 {
		return None;
	}
	let wa = ((b[1] - c[1]) * (p[0] - c[0]) + (c[0] - b[0]) * (p[1] - c[1])) / det;
	let wb = ((c[1] - a[1]) * (p[0] - c[0]) + (a[0] - c[0]) * (p[1] - c[1])) / det;
	let wc = 1.0 - wa - wb;
	const EPS: f32 = -1e-5;
	(wa >= EPS && wb >= EPS && wc >= EPS).then(|| [wa.max(0.0), wb.max(0.0), wc.max(0.0)])
}

/// Bowyer-Watson Delaunay triangulation; returns no triangles for fewer than 3 non-collinear points.
fn triangulate(points: &[[f32; 2]]) -> Vec<[usize; 3]> {
	let n = points.len();
	if n < 3 {
		return Vec::new();
	}
	let (mut min, mut max) = ([f32::MAX; 2], [f32::MIN; 2]);
	for p in points {
		for k in 0..2 {
			min[k] = min[k].min(p[k]);
			max[k] = max[k].max(p[k]);
		}
	}
	let span = (max[0] - min[0]).max(max[1] - min[1]).max(1e-3) * 20.0;
	let mid = [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5];
	let mut verts: Vec<[f32; 2]> = points.to_vec();
	verts.push([mid[0] - span, mid[1] - span]);
	verts.push([mid[0] + span, mid[1] - span]);
	verts.push([mid[0], mid[1] + span]);
	let mut tris: Vec<[usize; 3]> = vec![[n, n + 1, n + 2]];

	let in_circumcircle = |t: &[usize; 3], p: [f32; 2]| {
		let [a, b, c] = t.map(|i| verts[i]);
		let d = 2.0 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
		if d.abs() < 1e-12 {
			return false;
		}
		let sq = |v: [f32; 2]| v[0] * v[0] + v[1] * v[1];
		let ux = (sq(a) * (b[1] - c[1]) + sq(b) * (c[1] - a[1]) + sq(c) * (a[1] - b[1])) / d;
		let uy = (sq(a) * (c[0] - b[0]) + sq(b) * (a[0] - c[0]) + sq(c) * (b[0] - a[0])) / d;
		let r2 = (a[0] - ux).powi(2) + (a[1] - uy).powi(2);
		(p[0] - ux).powi(2) + (p[1] - uy).powi(2) < r2 * (1.0 - 1e-6)
	};

	for (i, &p) in points.iter().enumerate() {
		let (bad, good): (Vec<[usize; 3]>, Vec<[usize; 3]>) = tris.iter().partition(|t| in_circumcircle(t, p));
		let mut boundary: Vec<(usize, usize)> = Vec::new();
		for t in &bad {
			for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
				let shared = bad
					.iter()
					.filter(|o| *o != t)
					.any(|o| o.contains(&a) && o.contains(&b));
				if !shared {
					boundary.push((a, b));
				}
			}
		}
		tris = good;
		tris.extend(boundary.into_iter().map(|(a, b)| [a, b, i]));
	}
	tris.retain(|t| t.iter().all(|&v| v < n));
	tris
}


#[cfg(test)]
mod tests {
	use mochi_files::manimgraph::AnimGraphDesc;
	use mochi_math::{Quat, Vec3};
	use super::*;
	use crate::{AnimChannelPath, AnimInterpolation, AnimationChannel, AnimationClip, RigNode, RigSkin};

	/// Root + one bone; each clip holds the bone at a constant x so the output identifies the blend.
	fn rig(clips: &[(&str, f32, f32)]) -> Arc<SkeletonRig> {
		let node = |name: &str, parent| RigNode {
			name: name.into(),
			parent,
			translation: Vec3::ZERO,
			rotation: Quat::IDENTITY,
			scale: Vec3::ONE,
		};
		let clips = clips
			.iter()
			.map(|&(name, x, duration)| AnimationClip {
				name: name.into(),
				duration,
				channels: vec![AnimationChannel {
					node_index: 1,
					path: AnimChannelPath::Translation,
					interpolation: AnimInterpolation::Linear,
					timestamps: vec![0.0, duration],
					values: vec![x, 0.0, 0.0, x, 0.0, 0.0],
				}],
			})
			.collect();
		Arc::new(SkeletonRig::new(
			vec![node("Root", None), node("Bone", Some(0))],
			vec![RigSkin {
				name: "skin".into(),
				joint_node_indices: vec![1],
				inverse_bind_matrices: vec![Mat4x4::IDENTITY],
			}],
			clips,
		))
	}

	fn animator(rig: Arc<SkeletonRig>, ron_src: &str) -> AnimatorState {
		let desc: AnimGraphDesc = ron::from_str(ron_src).unwrap();
		AnimatorState::new(Arc::new(AnimGraph::new(&desc).unwrap()), rig, 0)
	}

	fn bone_x(a: &mut AnimatorState, dt: f32) -> f32 {
		let mut skel = Skeleton::from_matrices(Vec::new());
		a.evaluate(dt, &mut skel, None);
		skel.joint_matrices[0].rows[0].w
	}

	const LOCOMOTION: &str = r#"AnimGraph(
		parameters: [(name: "speed", kind: Float(0.0)), (name: "jump", kind: Trigger), (name: "air", kind: Bool(false))],
		layers: [(
			name: "Base",
			states: [
				(name: "Move", motion: Blend1D(param: "speed", clips: [("Run", 4.0), ("Idle", 0.0), ("Walk", 2.0)])),
				(name: "Jump", motion: Clip("Jump"), looping: false),
				(name: "Fall", motion: Clip("Fall")),
			],
			transitions: [
				(from: "Move", to: "Jump", conditions: [Trigger("jump")], duration: 0.0),
				(from: "Jump", to: "Move", duration: 0.0),
				(from: "*", to: "Fall", conditions: [IsTrue("air")], duration: 0.5),
			],
		)],
		events: [(clip: "Walk", time: 0.5, name: "step")],
	)"#;

	fn locomotion_rig() -> Arc<SkeletonRig> {
		rig(&[("Idle", 0.0, 1.0), ("Walk", 10.0, 1.0), ("Run", 20.0, 1.0), ("Jump", 100.0, 0.5), ("Fall", -50.0, 1.0)])
	}

	#[test]
	fn blend_1d_interpolates_between_sorted_thresholds() {
		let mut a = animator(locomotion_rig(), LOCOMOTION);
		assert!((bone_x(&mut a, 0.0) - 0.0).abs() < 1e-4);
		a.set_float("speed", 1.0);
		assert!((bone_x(&mut a, 0.0) - 5.0).abs() < 1e-4);
		a.set_float("speed", 3.0);
		assert!((bone_x(&mut a, 0.0) - 15.0).abs() < 1e-4);
		a.set_float("speed", 9.0);
		assert!((bone_x(&mut a, 0.0) - 20.0).abs() < 1e-4, "clamped to the last point");
	}

	#[test]
	fn triggers_fire_once_and_exit_time_returns() {
		let mut a = animator(locomotion_rig(), LOCOMOTION);
		assert!(a.set_trigger("jump"));
		bone_x(&mut a, 0.01);
		assert!(a.is_in_state(0, "Jump"));
		assert_eq!(a.param("jump"), Some(0.0), "trigger is consumed");
		assert!((bone_x(&mut a, 0.1) - 100.0).abs() < 1e-4);

		// Jump lasts 0.5 s; the condition-less transition back waits for its end.
		bone_x(&mut a, 0.3);
		assert!(a.is_in_state(0, "Jump"));
		bone_x(&mut a, 0.2);
		assert!(a.is_in_state(0, "Move"));
		assert!(!a.set_trigger("speed"), "wrong kind is rejected");
		assert!(!a.set_float("nope", 1.0));
	}

	#[test]
	fn any_state_transition_cross_fades() {
		let mut a = animator(locomotion_rig(), LOCOMOTION);
		a.set_float("speed", 2.0);
		a.set_bool("air", true);
		bone_x(&mut a, 0.0);
		assert!(a.is_in_state(0, "Fall") && a.is_transitioning(0));
		let mid = bone_x(&mut a, 0.25);
		assert!((mid - (-20.0)).abs() < 0.5, "halfway between Walk (10) and Fall (-50), got {mid}");
		bone_x(&mut a, 0.3);
		assert!(!a.is_transitioning(0));
		assert!((bone_x(&mut a, 0.0) + 50.0).abs() < 1e-4);
		bone_x(&mut a, 1.0);
		assert!(a.is_in_state(0, "Fall"), "any-state transitions never re-enter the current state");
	}

	#[test]
	fn events_fire_from_the_dominant_clip() {
		let mut a = animator(locomotion_rig(), LOCOMOTION);
		a.set_float("speed", 2.0);
		bone_x(&mut a, 0.4);
		assert!(!a.event_fired("step"));
		bone_x(&mut a, 0.2);
		assert!(a.event_fired("step"));
		bone_x(&mut a, 0.2);
		assert!(a.fired_events().is_empty());
	}

	#[test]
	fn blend_2d_uses_barycentric_weights_and_clamps_outside() {
		let src = r#"AnimGraph(
			parameters: [(name: "x", kind: Float(0.0)), (name: "y", kind: Float(0.0))],
			layers: [(name: "Base", states: [(name: "Strafe", motion: Blend2D(x: "x", y: "y", clips: [
				("C", 0.0, 0.0), ("R", 1.0, 0.0), ("F", 0.0, 1.0), ("L", -1.0, 0.0), ("B", 0.0, -1.0),
			]))])],
		)"#;
		let mut a = animator(rig(&[("C", 0.0, 1.0), ("R", 10.0, 1.0), ("F", 20.0, 1.0), ("L", 30.0, 1.0), ("B", 40.0, 1.0)]), src);
		assert!(bone_x(&mut a, 0.0).abs() < 1e-4);
		a.set_float("x", 1.0);
		assert!((bone_x(&mut a, 0.0) - 10.0).abs() < 1e-3);
		a.set_float("x", 0.25);
		a.set_float("y", 0.5);
		// Triangle C-R-F: weights C 0.25, R 0.25, F 0.5 -> 0 + 2.5 + 10.
		assert!((bone_x(&mut a, 0.0) - 12.5).abs() < 1e-3);
		a.set_float("x", 5.0);
		a.set_float("y", 0.0);
		assert!((bone_x(&mut a, 0.0) - 10.0).abs() < 1e-3, "outside the hull snaps to the nearest edge");
	}

	#[test]
	fn masked_override_and_additive_layers() {
		let src = r#"AnimGraph(
			layers: [
				(name: "Base", states: [(name: "Idle", motion: Clip("Idle"))]),
				(name: "Upper", weight: 0.5, mask: ["Bone"], states: [(name: "Aim", motion: Clip("Aim"))]),
				(name: "Add", blend: Additive, states: [(name: "Lean", motion: Clip("Lean"))]),
			],
		)"#;
		let mut a = animator(rig(&[("Idle", 2.0, 1.0), ("Aim", 10.0, 1.0), ("Lean", 1.0, 1.0)]), src);
		// Base 2, half-weight override towards 10 -> 6, plus additive +1 (bind is 0) -> 7.
		assert!((bone_x(&mut a, 0.0) - 7.0).abs() < 1e-4);
		assert!(a.set_layer_weight(1, 0.0));
		assert!((bone_x(&mut a, 0.0) - 3.0).abs() < 1e-4);
		assert_eq!(a.graph().layer_index("Add"), Some(2));
	}

	#[test]
	fn missing_clips_play_the_bind_pose() {
		let mut a = animator(rig(&[("Idle", 2.0, 1.0)]), r#"AnimGraph(layers: [(name: "B", states: [(name: "S", motion: Clip("Ghost"))])])"#);
		assert_eq!(bone_x(&mut a, 0.1), 0.0);
	}

	#[test]
	fn triangulation_covers_a_square_with_two_triangles() {
		let tris = triangulate(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
		assert_eq!(tris.len(), 2);
		assert!(triangulate(&[[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]]).is_empty(), "collinear points have no triangles");
	}
}
