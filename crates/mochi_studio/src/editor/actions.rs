// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! Every command of the editor: what the menus, the shortcuts, the command palette and the context menus run.


use std::sync::{Arc, Mutex};

use nimbus::core::UiTree;

use super::state::EditorState;


pub struct Command {
	pub id: &'static str,
	pub title: &'static str,
	pub shortcut: &'static str,
}

const fn command(id: &'static str, title: &'static str, shortcut: &'static str) -> Command {
	Command { id, title, shortcut }
}

pub const COMMANDS: &[Command] = &[
	command("CommandPalette", "Go to Anything...", "Ctrl+P"),
	command("FileSave", "Save Scene", "Ctrl+S"),
	command("ScenePlayPie", "Play / Stop", "F5"),
	command("ScenePause", "Pause / Resume", "F7"),
	command("SceneStep", "Step One Frame", "F8"),
	command("SceneFreeView", "Look Around While Playing", "F9"),
	command("ScenePlayExternal", "Run in Its Own Window", "F6"),
	command("FileBackToHub", "Back to Project Hub", ""),
	command("ProjectSettings", "Project Settings", ""),
	command("ExportDesktop", "Export for This Computer...", ""),
	command("ExportAndroid", "Export Android APK...", ""),
	command("EditUndo", "Undo", "Ctrl+Z"),
	command("EditRedo", "Redo", "Ctrl+Y"),
	command("EditCut", "Cut Entities", "Ctrl+X"),
	command("EditCopy", "Copy Entities", "Ctrl+C"),
	command("EditPaste", "Paste Entities", "Ctrl+V"),
	command("EditPasteChild", "Paste as Children", "Ctrl+Shift+V"),
	command("EditDuplicateEntity", "Duplicate Entities", "Ctrl+D"),
	command("EditAddComponent", "Add Component...", "Ctrl+Shift+A"),
	command("EditRenameEntity", "Rename Entity", "F2"),
	command("EditGroup", "Group Entities", "Ctrl+G"),
	command("EditUnparent", "Move to the Top of the Scene", "Shift+P"),
	command("EditSelectAll", "Select All Entities", "Ctrl+A"),
	command("EditDeleteEntity", "Delete Entities", "Delete"),
	command("EditSavePrefab", "Save Entity as Prefab", ""),
	command("CreateEmpty", "Create: Empty Entity", "Ctrl+Shift+N"),
	command("CreateChild", "Create: Child Entity", "Alt+Shift+N"),
	command("CreateCube", "Create: Cube", ""),
	command("CreateSphere", "Create: Sphere", ""),
	command("CreatePlane", "Create: Plane", ""),
	command("CreatePhysicsCube", "Create: Physics Cube", ""),
	command("CreateSprite", "Create: Sprite", ""),
	command("CreateAnimatedSprite", "Create: Animated Sprite", ""),
	command("CreateTilemap", "Create: Tilemap", ""),
	command("CreateCamera", "Create: Camera", ""),
	command("CreateCamera2d", "Create: 2D Camera", ""),
	command("CreateSubViewport", "Create: Sub Viewport", ""),
	command("CreateDirLight", "Create: Directional Light", ""),
	command("CreatePointLight", "Create: Point Light", ""),
	command("CreateSpotLight", "Create: Spot Light", ""),
	command("CreateParticleEmitter", "Create: Particle Emitter", ""),
	command("CreateFogVolume", "Create: Fog Volume", ""),
	command("CreateVoxelGiVolume", "Create: Voxel GI Volume", ""),
	command("CreateCharacter", "Create: Character", ""),
	command("ViewFocusSelected", "Focus on the Selection", "F"),
	command("ViewToggle2d", "2D View", "Ctrl+2"),
	command("ViewFront", "View from the Front", "Alt+1"),
	command("ViewRight", "View from the Right", "Alt+3"),
	command("ViewTop", "View from the Top", "Alt+7"),
	command("ViewToggleGrid", "Show / Hide Grid", ""),
	command("ViewToggleGizmos", "Show / Hide Light and Camera Icons", ""),
	command("ViewToggleColliders", "Show / Hide All Colliders", ""),
	command("ViewToggleNavMesh", "Show / Hide NavMesh", ""),
	command("BakeNavMesh", "Bake NavMesh", ""),
	command("OpenShaderBuilder", "Shader Builder", ""),
	command("ViewResetDockLayout", "Reset Panel Layout", ""),
	command("ViewThemeDark", "Dark Theme", ""),
	command("ViewThemeLight", "Light Theme", ""),
	command("ConsoleClear", "Clear Console", "Ctrl+L"),
	command("HelpShortcuts", "Keyboard Shortcuts", "F1"),
	command("HelpAbout", "About Mochi Studio", ""),
];

pub fn shortcut_of(id: &str) -> &'static str {
	COMMANDS.iter().find(|c| c.id == id).map_or("", |c| c.shortcut)
}

/// Runs a command by its id, after what is going on now.
pub fn run(state: &Arc<Mutex<EditorState>>, id: &str) {
	let run = state.lock().unwrap().run_command.clone();
	if let Some(run) = run {
		run(id);
	}
}

/// Every shortcut of [`COMMANDS`]; `F` works only over the viewport, which handles it itself.
pub fn register_shortcuts(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>) {
	for command in COMMANDS.iter().filter(|c| c.shortcut.len() > 1) {
		let state = Arc::clone(state);
		tree.register_shortcut_str(command.shortcut, move || run(&state, command.id));
	}
	let state = Arc::clone(state);
	tree.register_shortcut_str("Ctrl+K", move || run(&state, "CommandPalette"));
}


#[cfg(test)]
mod tests {
	use std::collections::HashSet;

	use super::*;

	#[test]
	fn ids_and_shortcuts_are_unique_and_every_menu_item_is_a_command() {
		let ids: HashSet<_> = COMMANDS.iter().map(|c| c.id).collect();
		assert_eq!(ids.len(), COMMANDS.len());
		let keys: Vec<_> = COMMANDS.iter().map(|c| c.shortcut).filter(|s| !s.is_empty()).collect();
		assert_eq!(keys.iter().collect::<HashSet<_>>().len(), keys.len());
		let layout = include_str!("../../design/editor.qdl");
		for (at, _) in layout.match_indices("action: \"").filter(|(at, _)| !layout[..*at].ends_with("on_")) {
			let id = layout[at + 9..].split('"').next().unwrap();
			assert!(ids.contains(id) || id.starts_with("ViewRadius"), "{id} is not a command");
		}
	}
}
