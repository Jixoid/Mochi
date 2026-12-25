// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::{Arc, Mutex};

use nimbus::core::UiTree;
use nimbus::ui::{Text, TitleBar};
use nimbus::ext::gizmo::{
	GizmoCamera, OrientationGizmo, Quat as GizmoQuat, Rad as GizmoRad, Transform as GizmoTransform, TransformGizmo, Vec3 as GizmoVec3,
};

use super::state::{CameraDragMode, EditorState};


pub fn update_header_and_status(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, status_override: Option<String>) {
	let (ids, title_text, backend_text) = {
		let guard = state.lock().unwrap();
		let Some(ids) = guard.ids else { return };
		let star = if guard.scene.dirty() { " *" } else { "" };
		let me = guard.session.link().actor().session;
		let others: Vec<String> = guard.scene.presence().iter().filter(|p| p.actor.session != me).map(|p| p.actor.label()).collect();
		let server = crate::studio_options().server.map(|addr| format!(" @ {addr}")).unwrap_or_default();
		let with = if others.is_empty() { String::new() } else { format!("  ·  with {}", others.join(", ")) };
		(ids, format!("{}{star}{server}{with}", guard.entry.title), guard.backend_summary())
	};

	if let Some(tb) = tree.get_widget_mut::<TitleBar>(ids.titlebar) {
		tb.title = format!("Mochi Studio — {title_text}");
	}
	if let Some(title) = tree.get_widget_mut::<Text>(ids.scene_title) {
		title.text = title_text;
	}
	if let Some(backend) = tree.get_widget_mut::<Text>(ids.backend_info_text) {
		backend.text = backend_text;
	}
	if let Some(msg) = status_override
		&& let Some(status) = tree.get_widget_mut::<Text>(ids.status_text)
	{
		status.text = msg;
	}

	tree.needs_layout = true;
	tree.needs_redraw = true;
}


pub fn sync_gizmo_camera(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, animate: bool) {
	let (ids, w, h, view) = {
		let guard = state.lock().unwrap();
		let Some(ids) = guard.ids else { return };
		(
			ids,
			guard.viewport_size.0,
			guard.viewport_size.1,
			guard.camera.view(),
		)
	};

	let aspect = if h > 0 { w as f32 / h as f32 } else { 16.0 / 9.0 };
	let [x, y, z] = view.target;
	let mut cam = GizmoCamera::from_orbit(
		GizmoVec3::new(x, y, z),
		view.distance,
		view.yaw_deg.to_radians(),
		view.pitch_deg.to_radians(),
		GizmoRad::new(60.0f32.to_radians()),
		aspect,
	);
	if view.flat {
		cam = cam.orthographic();
	}
	tree.set_visible(ids.orientation_gizmo, !view.flat);

	if let Some(tg) = tree.get_widget_mut::<TransformGizmo>(ids.transform_gizmo) {
		if animate {
			tg.animate_camera(cam);
		} else {
			tg.set_camera(cam);
		}
	}
	if let Some(og) = tree.get_widget_mut::<OrientationGizmo>(ids.orientation_gizmo) {
		if animate {
			og.animate_camera(cam);
		} else {
			og.set_camera(cam);
		}
	}
	tree.needs_redraw = true;
}


pub fn sync_gizmo_from_selection(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>) {
	let (ids, tf_opt) = {
		let mut guard = state.lock().unwrap();
		let Some(ids) = guard.ids else { return };
		let settings = guard.selected_index.is_some_and(|i| guard.is_environment(i));
		let path = guard.selected_paths().pop().filter(|_| !settings);
		let tf_opt = path.and_then(|p| guard.node_placement(&p)).map(|(parent, local, _)| parent * local);
		(ids, tf_opt)
	};

	match tf_opt {
		Some(tf) => {
			tree.set_visible(ids.transform_gizmo, true);
			if let Some(tg) = tree.get_widget_mut::<TransformGizmo>(ids.transform_gizmo) {
				tg.transform = GizmoTransform {
					translation: GizmoVec3::new(tf.translation.x, tf.translation.y, tf.translation.z),
					rotation: GizmoQuat::new(tf.rotation.x, tf.rotation.y, tf.rotation.z, tf.rotation.w),
					scale: GizmoVec3::new(tf.scale.x, tf.scale.y, tf.scale.z),
				};
			}
		}
		None => {
			tree.set_visible(ids.transform_gizmo, false);
		}
	}
	tree.needs_redraw = true;
}


pub fn update_viewport_hud(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>) {
	let (ids, w, h, count, yaw, pitch, dist, flat, drag_mode, fly_speed, is_playing) = {
		let guard = state.lock().unwrap();
		let Some(ids) = guard.ids else { return };
		(
			ids,
			guard.viewport_size.0,
			guard.viewport_size.1,
			guard.scene.entities.len(),
			guard.camera.yaw_deg,
			guard.camera.pitch_deg,
			guard.camera.distance,
			guard.camera.flat,
			guard.camera.drag_mode,
			guard.camera.fly_speed,
			guard.is_playing,
		)
	};

	if let Some(hud) = tree.get_widget_mut::<Text>(ids.viewport_hud) {
		let mode = if is_playing { "▶ PLAYING • " } else { "" };
		hud.text = format!("{mode}Viewport • {w}x{h} • {count} entities");
	}
	if let Some(cam_hud) = tree.get_widget_mut::<Text>(ids.viewport_camera_hud) {
		let mode_label = match drag_mode {
			CameraDragMode::Freelook => format!("Fly ({fly_speed:.1} m/s)"),
			CameraDragMode::Pan => "Pan".to_string(),
			CameraDragMode::Orbit | CameraDragMode::None => "Orbit".to_string(),
		};
		cam_hud.text = if flat {
			format!("2D  ·  {:.1} units high", dist * 2.0 * 30.0f32.to_radians().tan())
		} else {
			format!("{mode_label}: Yaw {yaw:.1}°  Pitch {pitch:.1}°  Zoom {dist:.1}")
		};
	}
	if let Some(size_txt) = tree.get_widget_mut::<Text>(ids.viewport_size_text) {
		size_txt.text = format!("Viewport: {w}x{h}");
	}

	tree.needs_layout = true;
	tree.needs_redraw = true;
}


pub fn focus_selected_entity(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>) {
	let focused = {
		let mut guard = state.lock().unwrap();
		let paths = guard.selected_paths();
		let mut target_pos = [0.0; 3];
		for path in &paths {
			let at = guard.node_placement(path).map_or(Default::default(), |(parent, local, _)| (parent * local).translation);
			for (sum, v) in target_pos.iter_mut().zip([at.x, at.y, at.z]) {
				*sum += v / paths.len() as f32;
			}
		}
		guard.camera.target = target_pos;
		if !guard.camera.flat {
			guard.camera.distance = guard.camera.distance.clamp(3.5, 8.0);
		}
		guard.vp_ctrl.update_camera(guard.camera.view());
		target_pos
	};
	sync_gizmo_camera(tree, state, true);
	update_viewport_hud(tree, state);
	update_header_and_status(
		tree,
		state,
		Some(format!("Focused: ({:.1}, {:.1}, {:.1})", focused[0], focused[1], focused[2])),
	);
}
