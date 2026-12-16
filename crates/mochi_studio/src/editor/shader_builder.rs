// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::fs;
use std::sync::{Arc, Mutex};

use mochi_files::masset_raw::{AssetSource, CookOptions, RawAsset};
use mochi_files::mscene::PostProcessSettings;
use mochi_files::shader_graph::{ShaderGraph, ShaderGraphLink, ShaderGraphNode, ShaderKind, ShaderNodeCategory, ShaderNodeKind};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::ext::dock::{DockArea, DockPane, DockZone};
use nimbus::ext::purple_print::{NodeBindKind, PurplePrintNode, PurplePrintView};
use nimbus::math::Color;
use nimbus::ui::{Button, ButtonVariant, ComboBox, Edit, HBox, Spacer, Text, Toast, ToastKind, VBox};

use super::console::push_console_log;
use super::state::EditorState;
use super::viewport::update_header_and_status;


pub const SHADER_BUILDER_TITLE: &str = "Shader Builder";

#[derive(Clone, Debug)]
pub struct ShaderBuilderState {
	pub pane_id: Option<ObjectID>,
	pub view_id: Option<ObjectID>,
	pub graph: ShaderGraph,
	pub node_widgets: HashMap<ObjectID, u32>,
	pub next_node_id: u32,
	pub selected_add_kind: usize,
}

impl Default for ShaderBuilderState {
	fn default() -> Self {
		Self {
			pane_id: None,
			view_id: None,
			graph: ShaderGraph::default_post_process("custom_post"),
			node_widgets: HashMap::new(),
			next_node_id: 3,
			selected_add_kind: 0,
		}
	}
}

fn palette_entries(kind: ShaderKind) -> Vec<(&'static str, ShaderNodeKind)> {
	match kind {
		ShaderKind::PostProcess => vec![
			("Screen Color", ShaderNodeKind::ScreenColor),
			("Scene Depth", ShaderNodeKind::SceneDepth),
			("Velocity", ShaderNodeKind::Velocity),
			("UV", ShaderNodeKind::Uv),
			("Resolution", ShaderNodeKind::Resolution),
			("Time", ShaderNodeKind::Time),
			("Param 0", ShaderNodeKind::ParamFloat { index: 0 }),
			("Param 1", ShaderNodeKind::ParamFloat { index: 1 }),
			("Param 2", ShaderNodeKind::ParamFloat { index: 2 }),
			("Param 3", ShaderNodeKind::ParamFloat { index: 3 }),
			("Const Float (0.5)", ShaderNodeKind::ConstFloat(0.5)),
			("Add", ShaderNodeKind::Add),
			("Subtract", ShaderNodeKind::Sub),
			("Multiply", ShaderNodeKind::Mul),
			("Mix (Lerp)", ShaderNodeKind::Mix),
			("1 - X (Invert)", ShaderNodeKind::OneMinus),
			("Grayscale", ShaderNodeKind::Grayscale),
			("Clamp 0..1", ShaderNodeKind::Clamp),
			("Sin", ShaderNodeKind::Sin),
			("Cos", ShaderNodeKind::Cos),
			("Abs", ShaderNodeKind::Abs),
			("Sample Screen Offset", ShaderNodeKind::SampleScreenOffset),
		],
		ShaderKind::ObjectSurface => vec![
			("Material BaseColor", ShaderNodeKind::BaseColor),
			("Material Emissive", ShaderNodeKind::MatEmissive),
			("Albedo Texture", ShaderNodeKind::AlbedoTexture),
			("World Pos", ShaderNodeKind::WorldPos),
			("World Normal", ShaderNodeKind::WorldNormal),
			("View Dir", ShaderNodeKind::ViewDir),
			("Vertex Color", ShaderNodeKind::VertexColor),
			("Fresnel", ShaderNodeKind::Fresnel),
			("UV", ShaderNodeKind::Uv),
			("Const Float (0.5)", ShaderNodeKind::ConstFloat(0.5)),
			("Add", ShaderNodeKind::Add),
			("Subtract", ShaderNodeKind::Sub),
			("Multiply", ShaderNodeKind::Mul),
			("Mix (Lerp)", ShaderNodeKind::Mix),
			("1 - X (Invert)", ShaderNodeKind::OneMinus),
			("Grayscale", ShaderNodeKind::Grayscale),
			("Clamp 0..1", ShaderNodeKind::Clamp),
		],
	}
}

fn node_accent_color(cat: ShaderNodeCategory) -> Color {
	match cat {
		ShaderNodeCategory::Input => Color::rgb(0.22, 0.45, 0.68),
		ShaderNodeCategory::Op => Color::rgb(0.38, 0.32, 0.62),
		ShaderNodeCategory::Output => Color::rgb(0.65, 0.28, 0.34),
	}
}

fn insert_graph_node(tree: &mut UiTree, view_id: ObjectID, node: &ShaderGraphNode) -> ObjectID {
	let mut builder = PurplePrintNode::builder()
		.title(node.kind.title())
		.position(node.position[0], node.position[1])
		.width(190.0)
		.color(node_accent_color(node.kind.category()));

	for pin in node.kind.inputs() {
		builder = builder.input_typed(pin.name, NodeBindKind::Circle, "any");
	}
	for pin in node.kind.outputs() {
		builder = builder.output_typed(pin.name, NodeBindKind::Circle, "any");
	}

	tree.insert_child(view_id, builder.build())
}

fn populate_purple_print(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>) {
	let (view_id, graph) = {
		let guard = state.lock().unwrap();
		(guard.shader_builder.view_id, guard.shader_builder.graph.clone())
	};
	let Some(view_id) = view_id else {
		return;
	};

	let existing_children: Vec<ObjectID> = tree.children(view_id).to_vec();
	for child in existing_children {
		tree.remove(child);
	}

	if let Some(view) = tree.get_widget_mut::<PurplePrintView>(view_id) {
		view.connections.clear();
	}

	let mut id_to_widget: HashMap<u32, ObjectID> = HashMap::new();
	let mut widget_to_id: HashMap<ObjectID, u32> = HashMap::new();

	for node in &graph.nodes {
		let obj_id = insert_graph_node(tree, view_id, node);
		id_to_widget.insert(node.id, obj_id);
		widget_to_id.insert(obj_id, node.id);
	}

	if let Some(view) = tree.get_widget_mut::<PurplePrintView>(view_id) {
		for link in &graph.links {
			if let (Some(&from_obj), Some(&to_obj)) = (id_to_widget.get(&link.from_node), id_to_widget.get(&link.to_node)) {
				view.connect(from_obj, link.from_pin, to_obj, link.to_pin);
			}
		}
	}

	let max_id = graph.nodes.iter().map(|n| n.id).max().unwrap_or(0);
	let mut guard = state.lock().unwrap();
	guard.shader_builder.node_widgets = widget_to_id;
	guard.shader_builder.next_node_id = max_id + 1;
}

fn sync_graph_from_view(tree: &UiTree, state: &Arc<Mutex<EditorState>>) {
	let (view_id, widget_to_id) = {
		let guard = state.lock().unwrap();
		(guard.shader_builder.view_id, guard.shader_builder.node_widgets.clone())
	};
	let Some(view_id) = view_id else {
		return;
	};

	let mut updated_positions: HashMap<u32, [f32; 2]> = HashMap::new();
	for (&obj_id, &node_id) in &widget_to_id {
		if let Some(node_w) = tree.get_widget::<PurplePrintNode>(obj_id) {
			updated_positions.insert(node_id, [node_w.position.x, node_w.position.y]);
		}
	}

	let new_links: Vec<ShaderGraphLink> = tree
		.get_widget::<PurplePrintView>(view_id)
		.map(|v| {
			v.connections
				.iter()
				.filter_map(|c| {
					let from_node = widget_to_id.get(&c.from_node).copied()?;
					let to_node = widget_to_id.get(&c.to_node).copied()?;
					Some(ShaderGraphLink {
						from_node,
						from_pin: c.from_pin,
						to_node,
						to_pin: c.to_pin,
					})
				})
				.collect()
		})
		.unwrap_or_default();

	let mut guard = state.lock().unwrap();
	for node in &mut guard.shader_builder.graph.nodes {
		if let Some(&pos) = updated_positions.get(&node.id) {
			node.position = pos;
		}
	}
	guard.shader_builder.graph.links = new_links;
}

fn save_and_compile_graph(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>) {
	sync_graph_from_view(tree, state);

	let (project_dir, graph, pp_desc) = {
		let guard = state.lock().unwrap();
		(
			guard.entry.project_dir.clone(),
			guard.shader_builder.graph.clone(),
			PostProcessSettings::from(&guard.scene.settings.post_process),
		)
	};

	let safe_name: String = graph
		.name
		.chars()
		.map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
		.collect();
	let safe_name = if safe_name.is_empty() {
		"custom_post".to_string()
	} else {
		safe_name
	};

	let qw_src = match graph.generate_qw() {
		Ok(s) => s,
		Err(err) => {
			push_console_log(tree, state, "SHADER", &err);
			Toast::builder().title("Shader Error").message(err).kind(ToastKind::Error).show(tree);
			return;
		}
	};

	let shaders_dir = project_dir.join("shaders");
	let target_shaders_dir = project_dir.join("target").join("shaders");
	if let Err(err) = fs::create_dir_all(&shaders_dir).and_then(|_| fs::create_dir_all(&target_shaders_dir)) {
		let msg = format!("Failed to create folder: {err}");
		push_console_log(tree, state, "SHADER", &msg);
		Toast::builder().title("Shader Error").message(msg).kind(ToastKind::Error).show(tree);
		return;
	}

	let graph_path = shaders_dir.join(format!("{safe_name}.mshader.ron"));
	let qw_path = shaders_dir.join(format!("{safe_name}.qw"));
	let asset_ron_path = shaders_dir.join(format!("{safe_name}.masset.ron"));
	let compiled_path = target_shaders_dir.join(format!("{safe_name}.masset"));

	let graph_ron = match ron::ser::to_string_pretty(&graph, ron::ser::PrettyConfig::default()) {
		Ok(s) => s,
		Err(err) => {
			let msg = format!("Graph RON error: {err}");
			push_console_log(tree, state, "SHADER", &msg);
			return;
		}
	};

	let raw_asset = RawAsset {
		name: safe_name.clone(),
		source: AssetSource::ShaderGraph(format!("shaders/{safe_name}.mshader.ron")),
		scale: 1.0,
		forward: Default::default(),
		exclude_meshes: Vec::new(),
		materials: Vec::new(),
		options: CookOptions::default(),
	};
	let asset_ron = match ron::ser::to_string_pretty(&raw_asset, ron::ser::PrettyConfig::default()) {
		Ok(s) => s,
		Err(err) => {
			let msg = format!("Asset RON error: {err}");
			push_console_log(tree, state, "SHADER", &msg);
			return;
		}
	};

	if let Err(err) = fs::write(&graph_path, &graph_ron)
		.and_then(|_| fs::write(&qw_path, &qw_src))
		.and_then(|_| fs::write(&asset_ron_path, &asset_ron))
	{
		let msg = format!("Failed to write file: {err}");
		push_console_log(tree, state, "SHADER", &msg);
		Toast::builder().title("Shader Error").message(msg).kind(ToastKind::Error).show(tree);
		return;
	}

	match RawAsset::compile_file(&project_dir, &asset_ron_path) {
		Ok(compiled_bytes) => {
			if let Err(err) = fs::write(&compiled_path, &compiled_bytes) {
				let msg = format!("Failed to write compiled .masset: {err}");
				push_console_log(tree, state, "SHADER", &msg);
				Toast::builder().title("Shader Error").message(msg).kind(ToastKind::Error).show(tree);
				return;
			}
			{
				let guard = state.lock().unwrap();
				if graph.kind == ShaderKind::PostProcess {
					guard.vp_ctrl.update_post_process(pp_desc);
				} else {
					guard.reload_viewport_scene();
				}
			}
			let msg = format!("Shader compiled: shaders/{safe_name}.masset ({} B)", compiled_bytes.len());
			push_console_log(tree, state, "SHADER", &msg);
			update_header_and_status(tree, state, Some(msg.clone()));
			Toast::builder()
				.title("Shader Compiled")
				.message(msg)
				.kind(ToastKind::Success)
				.show(tree);
		}
		Err(err) => {
			let msg = format!("Compile error: {err}");
			push_console_log(tree, state, "SHADER", &msg);
			Toast::builder()
				.title("QW Shader Error")
				.message(msg)
				.kind(ToastKind::Error)
				.show(tree);
		}
	}
}

pub fn open_shader_builder(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let (dock_id, anchor_pane, existing_pane) = {
		let guard = state.lock().unwrap();
		let Some(ids) = &guard.ids else {
			return;
		};
		(ids.dock_area, ids.initial_scene_pane, guard.shader_builder.pane_id)
	};

	if let Some(pane_id) = existing_pane
		&& tree.get_widget::<DockPane>(pane_id).is_some()
	{
		if let Some(dock) = tree.get_widget_mut::<DockArea>(dock_id) {
			dock.activate_pane(pane_id);
		}
		return;
	}

	let pane_id = tree.insert_child(
		dock_id,
		DockPane::builder()
			.title(SHADER_BUILDER_TITLE)
			.closable(true)
			.slot(DockZone::Center)
			.padding(4.0)
			.build(),
	);
	if let Some(dock) = tree.get_widget_mut::<DockArea>(dock_id)
		&& !dock.root.move_pane_to(pane_id, anchor_pane, DockZone::Center)
	{
		dock.dock_pane(pane_id, DockZone::Center);
	}

	build_shader_builder_contents(tree, pane_id, state, tasks);

	if let Some(dock) = tree.get_widget_mut::<DockArea>(dock_id) {
		dock.activate_pane(pane_id);
	}
}

pub fn open_shader_builder_file(
	tree: &mut UiTree,
	state: &Arc<Mutex<EditorState>>,
	tasks: &TaskQueue,
	path: std::path::PathBuf,
) {
	let src = match fs::read_to_string(&path) {
		Ok(s) => s,
		Err(err) => {
			let msg = format!("Failed to read shader graph: {err}");
			push_console_log(tree, state, "SHADER", &msg);
			Toast::builder().title("Shader Error").message(msg).kind(ToastKind::Error).show(tree);
			return;
		}
	};
	let graph: ShaderGraph = match ron::from_str(&src) {
		Ok(g) => g,
		Err(err) => {
			let msg = format!("Invalid .mshader.ron: {err}");
			push_console_log(tree, state, "SHADER", &msg);
			Toast::builder().title("Shader Error").message(msg).kind(ToastKind::Error).show(tree);
			return;
		}
	};

	let next_id = graph.nodes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
	let existing_pane = {
		let mut guard = state.lock().unwrap();
		guard.shader_builder.graph = graph;
		guard.shader_builder.next_node_id = next_id;
		guard.shader_builder.selected_add_kind = 0;
		guard.shader_builder.node_widgets.clear();
		guard.shader_builder.pane_id
	};

	if let Some(pane_id) = existing_pane
		&& tree.get_widget::<DockPane>(pane_id).is_some()
	{
		super::state::clear_children(tree, pane_id);
		build_shader_builder_contents(tree, pane_id, state, tasks);
		let dock_id = state.lock().unwrap().ids.map(|i| i.dock_area);
		if let Some(dock_id) = dock_id
			&& let Some(dock) = tree.get_widget_mut::<DockArea>(dock_id)
		{
			dock.activate_pane(pane_id);
		}
	} else {
		open_shader_builder(tree, state, tasks);
	}

	let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("shader.mshader.ron");
	let msg = format!("Opened Shader Graph: {name}");
	push_console_log(tree, state, "SHADER", &msg);
	update_header_and_status(tree, state, Some(msg));
}

fn build_shader_builder_contents(tree: &mut UiTree, pane_id: ObjectID, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	let root_vbox = tree.insert_child(pane_id, VBox::builder().spacing(6.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(root_vbox, Some(Anchor::Fill));

	let toolbar = tree.insert_child(root_vbox, HBox::builder().spacing(6.0).paddings(4.0).build());
	tree.set_anchor(toolbar, Some(Anchor::TopFill));

	let (initial_name, initial_choice, initial_kind) = {
		let guard = state.lock().unwrap();
		(
			guard.shader_builder.graph.name.clone(),
			guard.shader_builder.selected_add_kind,
			guard.shader_builder.graph.kind,
		)
	};

	tree.insert_child(toolbar, Text::builder().text("Shader:").font_size(12.0).build());
	{
		let state_n = Arc::clone(state);
		tree.insert_child(
			toolbar,
			Edit::builder()
				.text(&initial_name)
				.on_changed(move |val: String| {
					state_n.lock().unwrap().shader_builder.graph.name = val;
				})
				.build(),
		);
	}

	{
		let state_kind = Arc::clone(state);
		let tasks_kind = tasks.clone();
		let selected_kind = match initial_kind {
			ShaderKind::PostProcess => 0,
			ShaderKind::ObjectSurface => 1,
		};
		tree.insert_child(
			toolbar,
			ComboBox::builder()
				.title("Mode")
				.items(vec!["Post-Process", "Object Surface"])
				.selected(selected_kind)
				.on_changed(move |sel: usize, _: String| {
					let new_kind = if sel == 1 {
						ShaderKind::ObjectSurface
					} else {
						ShaderKind::PostProcess
					};
					let st = Arc::clone(&state_kind);
					tasks_kind.push_tree(move |tree| {
						{
							let mut guard = st.lock().unwrap();
							if guard.shader_builder.graph.kind == new_kind {
								return;
							}
							let name = guard.shader_builder.graph.name.clone();
							guard.shader_builder.graph = match new_kind {
								ShaderKind::PostProcess => ShaderGraph::default_post_process(name),
								ShaderKind::ObjectSurface => ShaderGraph::default_object_surface(name),
							};
							guard.shader_builder.selected_add_kind = 0;
						}
						populate_purple_print(tree, &st);
					});
				})
				.build(),
		);
	}

	let palette = palette_entries(initial_kind);
	let palette_labels: Vec<&str> = palette.iter().map(|(label, _)| *label).collect();
	{
		let state_sel = Arc::clone(state);
		tree.insert_child(
			toolbar,
			ComboBox::builder()
				.title("Node")
				.items(palette_labels)
				.selected(initial_choice.min(palette.len() - 1))
				.on_changed(move |sel: usize, _: String| {
					state_sel.lock().unwrap().shader_builder.selected_add_kind = sel;
				})
				.build(),
		);
	}

	{
		let state_add = Arc::clone(state);
		let tasks_add = tasks.clone();
		tree.insert_child(
			toolbar,
			Button::builder()
				.text("+ Add Node")
				.font_size(12.0)
				.variant(ButtonVariant::Tonal)
				.on_click(move || {
					let st = Arc::clone(&state_add);
					tasks_add.push_tree(move |tree| {
						let (view_id, new_node) = {
							let mut guard = st.lock().unwrap();
							let Some(view_id) = guard.shader_builder.view_id else {
								return;
							};
							let palette = palette_entries(guard.shader_builder.graph.kind);
							let sel = guard.shader_builder.selected_add_kind.min(palette.len() - 1);
							let kind = palette[sel].1.clone();
							let id = guard.shader_builder.next_node_id;
							guard.shader_builder.next_node_id += 1;
							let offset = ((id % 6) as f32) * 32.0;
							let node = ShaderGraphNode {
								id,
								kind,
								position: [180.0 + offset, 100.0 + offset],
							};
							guard.shader_builder.graph.nodes.push(node.clone());
							(view_id, node)
						};
						let obj_id = insert_graph_node(tree, view_id, &new_node);
						st.lock().unwrap().shader_builder.node_widgets.insert(obj_id, new_node.id);
					});
				})
				.build(),
		);
	}

	tree.insert_child(toolbar, Spacer::builder().build());

	{
		let state_rst = Arc::clone(state);
		let tasks_rst = tasks.clone();
		tree.insert_child(
			toolbar,
			Button::builder()
				.text("Reset")
				.font_size(12.0)
				.variant(ButtonVariant::Outlined)
				.on_click(move || {
					let st = Arc::clone(&state_rst);
					tasks_rst.push_tree(move |tree| {
						{
							let mut guard = st.lock().unwrap();
							let name = guard.shader_builder.graph.name.clone();
							guard.shader_builder.graph = match guard.shader_builder.graph.kind {
								ShaderKind::PostProcess => ShaderGraph::default_post_process(name),
								ShaderKind::ObjectSurface => ShaderGraph::default_object_surface(name),
							};
						}
						populate_purple_print(tree, &st);
					});
				})
				.build(),
		);
	}

	{
		let state_save = Arc::clone(state);
		let tasks_save = tasks.clone();
		tree.insert_child(
			toolbar,
			Button::builder()
				.text("Save & Compile")
				.font_size(12.0)
				.variant(ButtonVariant::Filled)
				.on_click(move || {
					let st = Arc::clone(&state_save);
					tasks_save.push_tree(move |tree| {
						save_and_compile_graph(tree, &st);
					});
				})
				.build(),
		);
	}

	let view_id = tree.insert_child(root_vbox, PurplePrintView::builder().allow_cycles(false).build());
	tree.set_anchor(view_id, Some(Anchor::Fill));

	{
		let mut guard = state.lock().unwrap();
		guard.shader_builder.pane_id = Some(pane_id);
		guard.shader_builder.view_id = Some(view_id);
	}

	populate_purple_print(tree, state);
}

pub fn handle_pane_closed(state: &Arc<Mutex<EditorState>>, title: &str) -> bool {
	if title != SHADER_BUILDER_TITLE {
		return false;
	}
	let mut guard = state.lock().unwrap();
	guard.shader_builder.pane_id = None;
	guard.shader_builder.view_id = None;
	guard.shader_builder.node_widgets.clear();
	true
}
