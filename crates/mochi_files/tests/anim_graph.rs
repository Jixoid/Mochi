// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


#![cfg(feature = "raw")]

use mochi_files::manimgraph::{
	AnimConditionDesc, AnimGraphDesc, AnimGraphError, AnimLayerBlend, AnimMotionDesc, AnimParamKind,
};


const PLAYER: &str = r#"AnimGraph(
	parameters: [
		(name: "speed", kind: Float(0.0)),
		(name: "grounded", kind: Bool(true)),
		(name: "jump", kind: Trigger),
	],
	layers: [
		(
			name: "Base",
			states: [
				(name: "Locomotion", motion: Blend1D(param: "speed", clips: [("Idle", 0.0), ("Walk", 1.5), ("Run", 4.0)])),
				(name: "Jump", motion: Clip("Jump"), looping: false),
			],
			transitions: [
				(from: "Locomotion", to: "Jump", conditions: [Trigger("jump"), IsTrue("grounded")], duration: 0.1),
				(from: "Jump", to: "Locomotion", exit_time: Some(0.9)),
			],
		),
		(
			name: "Wave",
			weight: 0.5,
			blend: Additive,
			mask: ["Spine"],
			states: [(name: "Wave", motion: Clip("Wave"))],
		),
	],
	events: [(clip: "Walk", time: 0.3, name: "footstep")],
)"#;

fn parse(src: &str) -> Result<AnimGraphDesc, AnimGraphError> {
	AnimGraphDesc::from_ron_str(src)
}


#[test]
fn parses_with_defaults() {
	let g = parse(PLAYER).unwrap();
	assert_eq!(g.parameters[2].kind, AnimParamKind::Trigger);
	let base = &g.layers[0];
	assert_eq!((base.weight, base.blend, base.entry.as_str()), (1.0, AnimLayerBlend::Override, ""));
	assert!(base.mask.is_empty() && base.mask_children);
	assert!(base.states[0].looping && !base.states[1].looping);
	assert_eq!(base.states[0].speed, 1.0);
	assert!(matches!(&base.states[0].motion, AnimMotionDesc::Blend1D { clips, .. } if clips.len() == 3));
	assert_eq!(base.transitions[0].duration, 0.1);
	assert_eq!(base.transitions[1].duration, 0.2);
	assert_eq!(base.transitions[1].exit_time, Some(0.9));
	assert!(!base.transitions[0].interruptible);
	assert_eq!(base.transitions[0].conditions[0], AnimConditionDesc::Trigger("jump".into()));
	assert_eq!((g.layers[1].blend, g.layers[1].weight), (AnimLayerBlend::Additive, 0.5));
	assert_eq!(g.events[0].name, "footstep");
}

#[test]
fn cooked_bytes_round_trip() {
	let g = parse(PLAYER).unwrap();
	let bytes = g.to_bytes();
	assert_eq!(AnimGraphDesc::from_bytes(&bytes).unwrap(), g);
	assert!(matches!(AnimGraphDesc::from_bytes(&bytes[..20]), Err(AnimGraphError::Format(_))));
	let mut corrupt = bytes.clone();
	corrupt[32] = 99;
	assert!(matches!(AnimGraphDesc::from_bytes(&corrupt), Err(AnimGraphError::Format(_))));
}

#[test]
fn validation_reports_bad_references() {
	let bad = |from: &str, to: &str| PLAYER.replacen(from, to, 1);
	assert_eq!(parse("AnimGraph(layers: [])"), Err(AnimGraphError::NoLayers));
	assert!(matches!(
		parse(&bad(r#"to: "Jump""#, r#"to: "Fly""#)),
		Err(AnimGraphError::UnknownState { state, .. }) if state == "Fly"
	));
	assert_eq!(parse(&bad(r#"Trigger("jump")"#, r#"Trigger("dash")"#)), Err(AnimGraphError::UnknownParam("dash".into())));
	assert!(matches!(
		parse(&bad(r#"IsTrue("grounded")"#, r#"IsTrue("speed")"#)),
		Err(AnimGraphError::ParamKind { param, .. }) if param == "speed"
	));
	assert!(matches!(
		parse(&bad(r#"Blend1D(param: "speed""#, r#"Blend1D(param: "jump""#)),
		Err(AnimGraphError::ParamKind { param, .. }) if param == "jump"
	));
	assert!(matches!(
		parse(&bad(r#"(name: "Jump", motion"#, r#"(name: "Locomotion", motion"#)),
		Err(AnimGraphError::DuplicateState { .. })
	));
	assert!(matches!(
		parse(&bad(r#"("Idle", 0.0), ("Walk", 1.5), ("Run", 4.0)"#, "")),
		Err(AnimGraphError::EmptyBlend { .. })
	));
	assert!(matches!(parse("AnimGraph(layers: [(name: \"L\", states: [])])"), Err(AnimGraphError::EmptyLayer(_))));
}

#[test]
fn animator_component_cooks_to_the_binary_graph_path() {
	use mochi_files::mscene::{Component, MSceneReader};
	use mochi_files::mscene_raw::RawScene;

	let dir = std::env::temp_dir().join(format!("mochi_animgraph_cook_{}", std::process::id()));
	std::fs::create_dir_all(dir.join("scenes")).unwrap();
	let scene = r#"RawScene(name: "A", entities: [(name: "Hero", components: [Animator(graph: "anims/hero.manimgraph.ron")])])"#;
	let bytes = RawScene::compile_str(&dir, dir.join("scenes"), scene).unwrap();
	let reader = MSceneReader::load(&bytes).unwrap();
	assert_eq!(
		reader.data().entities[0].components,
		vec![Component::Animator {
			graph: "anims/hero.manimgraph".into()
		}]
	);
	let empty = r#"RawScene(name: "B", entities: [(name: "Hero", components: [Animator(graph: "")])])"#;
	let bytes = RawScene::compile_str(&dir, dir.join("scenes"), empty).unwrap();
	assert_eq!(
		MSceneReader::load(&bytes).unwrap().data().entities[0].components,
		vec![Component::Animator { graph: String::new() }],
		"an unset graph cooks fine and is ignored at load"
	);
	let _ = std::fs::remove_dir_all(dir);
}
