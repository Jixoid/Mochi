/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


pub mod editor;
pub mod hub;
pub mod projects;
pub mod scene_overlays;
pub mod viewport_renderer;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use nimbus::core::{Application, WidgetRegistry, Window};
use nimbus::math::Color;
use nimbus::theme::{ElevationTokens, Monet, RadiusTokens, StrokeTokens, Theme};

use crate::projects::{LaunchOptions, SceneEntry};
use crate::viewport_renderer::StudioViewportBridge;


fn register_studio_widgets() {
	let mut reg = WidgetRegistry::global().write().unwrap();
	nimbus::ui::register_widgets(&mut reg);
	nimbus::ext::dock::register_widgets(&mut reg);
	nimbus::ext::gizmo::register_widgets(&mut reg);
	nimbus::ext::inspector::register_widgets(&mut reg);
}


fn default_studio_theme() -> Theme {
	let monet = Monet::from_system().unwrap_or_else(|| {
		Monet::new(
			Color::from_oklch(0.675, 0.138, 65.0),
			Color::from_oklch(0.563, 0.038, 65.0),
			Color::from_oklch(0.517, 0.052, 300.0),
			true,
		)
	});

	Theme {
		elevation: ElevationTokens::default(),
		radius: RadiusTokens {
			none: 0.0,
			xsmall: 2.0,
			small: 4.0,
			medium: 6.0,
			large: 8.0,
			xlarge: 12.0,
			full: f32::MAX,
		},
		stroke: StrokeTokens::default(),
		monet,
	}
}


pub fn run(initial_scene: Option<PathBuf>) -> Result<(), Box<dyn std::error::Error>> {
	nimbus::except::start();
	register_studio_widgets();
	let theme = default_studio_theme();

	match initial_scene {
		Some(scene_path) => run_editor_window(scene_path, theme),
		None => run_welcome_window(theme),
	}
}


fn scene_entry_from_path(scene_path: PathBuf, fallback_root: &std::path::Path) -> SceneEntry {
	let project_dir = scene_path
		.parent()
		.and_then(|p| {
			if p.file_name().and_then(|n| n.to_str()) == Some("scenes") {
				p.parent()
			} else {
				Some(p)
			}
		})
		.unwrap_or(fallback_root)
		.to_path_buf();

	let title = scene_path.file_name().and_then(|s| s.to_str()).unwrap_or("Sahne").to_string();

	let display_path = scene_path.to_string_lossy().replace('\\', "/");
	SceneEntry {
		title,
		project_dir,
		scene_path,
		display_path,
	}
}


#[cfg(target_os = "android")]
pub fn run_android(android_app: winit::platform::android::activity::AndroidApp) -> Result<(), Box<dyn std::error::Error>> {
	nimbus::except::start();
	{
		use winit::platform::android::activity::WindowManagerFlags;
		android_app.set_window_flags(
			WindowManagerFlags::FULLSCREEN | WindowManagerFlags::LAYOUT_IN_SCREEN,
			WindowManagerFlags::empty(),
		);
	}
	register_studio_widgets();
	let theme = default_studio_theme();

	let data_dir = android_app
		.internal_data_path()
		.unwrap_or_else(|| PathBuf::from("/data/local/tmp/mochi_studio"));
	let scenes_dir = data_dir.join("scenes");
	let _ = std::fs::create_dir_all(&scenes_dir);
	let sample_scene = scenes_dir.join("physics_cubes.mscene.ron");
	if !sample_scene.exists() {
		let _ = std::fs::write(
			&sample_scene,
			include_str!("../../../test/physics_test/scenes/physics_cubes.mscene.ron"),
		);
	}

	let mut app = Application::new(theme);
	let theme = app.theme;
	let app_tasks = app.task_queue();

	let window_handle = app.create_window(Window::new("Mochi Studio", 960, 620));
	let main_window = app.window_mut(window_handle).ok_or("Failed to get Android Studio window")?;

	let tasks = main_window.task_queue();
	let (mut vp_bridge, vp_ctrl) = StudioViewportBridge::spawn(tasks.clone());
	let launch_options = Arc::new(Mutex::new(LaunchOptions::default()));

	mount_android_hub(main_window.tree_mut(), data_dir, theme, tasks, app_tasks, vp_ctrl, launch_options)?;

	app.set_on_pre_render(move |device, cmd_manager, window| {
		vp_bridge.poll(device, cmd_manager, window);
	});

	app
		.run_android(android_app)
		.map_err(|e| format!("Android application error: {e}"))?;
	Ok(())
}


#[cfg(target_os = "android")]
fn mount_android_hub(
	tree: &mut nimbus::core::UiTree,
	data_dir: PathBuf,
	theme: Theme,
	tasks: nimbus::core::TaskQueue,
	app_tasks: nimbus::core::TaskQueue,
	vp_ctrl: crate::viewport_renderer::ViewportController,
	launch_options: Arc<Mutex<LaunchOptions>>,
) -> Result<(), String> {
	let data_dir_open = data_dir.clone();
	let tasks_open = tasks.clone();
	let app_tasks_open = app_tasks.clone();
	let vp_ctrl_open = vp_ctrl.clone();
	let opts_open = Arc::clone(&launch_options);

	let on_open_scene: Arc<dyn Fn(PathBuf) + Send + Sync> = Arc::new(move |scene_path| {
		let entry = scene_entry_from_path(scene_path, &data_dir_open);
		let tasks_ed = tasks_open.clone();
		let app_tasks_ed = app_tasks_open.clone();
		let vp_ed = vp_ctrl_open.clone();
		let opts_ed = Arc::clone(&opts_open);
		let data_back = data_dir_open.clone();
		let tasks_back = tasks_open.clone();
		let app_tasks_back = app_tasks_open.clone();
		let vp_back = vp_ctrl_open.clone();
		let opts_back = Arc::clone(&opts_open);

		tasks_open.push_tree(move |tree| {
			let on_back: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
				let data_b = data_back.clone();
				let tasks_b = tasks_back.clone();
				let app_b = app_tasks_back.clone();
				let vp_b = vp_back.clone();
				let opts_b = Arc::clone(&opts_back);
				tasks_back.push_tree(move |tree| {
					let _ = mount_android_hub(tree, data_b, theme, tasks_b, app_b, vp_b, opts_b);
				});
			});

			editor::open_editor(tree, entry, opts_ed, vp_ed, theme, tasks_ed, app_tasks_ed, on_back);
		});
	});

	hub::mount_welcome(tree, data_dir, theme, &tasks, on_open_scene)
}


fn run_welcome_window(theme: Theme) -> Result<(), Box<dyn std::error::Error>> {
	let mut app = Application::new(theme);
	let theme = app.theme;

	let window_handle = app.create_window(Window::new("Mochi Studio — Hub", 960, 620));
	let main_window = app.window_mut(window_handle).ok_or("Failed to get welcome window")?;

	let tasks = main_window.task_queue();
	let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
	let open_tasks = tasks.clone();
	let on_open_scene: Arc<dyn Fn(PathBuf) + Send + Sync> = Arc::new(move |scene_path| {
		projects::launch_editor(&scene_path);
		open_tasks.push_window(|win| {
			win.close();
		});
	});
	hub::mount_welcome(main_window.tree_mut(), cwd, theme, &tasks, on_open_scene)?;

	app.run().map_err(|e| format!("Application error: {e}"))?;
	Ok(())
}


fn run_editor_window(scene_path: PathBuf, theme: Theme) -> Result<(), Box<dyn std::error::Error>> {
	let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
	let entry = scene_entry_from_path(scene_path, &cwd);
	let window_title = format!("Mochi Studio — {}", entry.title);

	let mut app = Application::new(theme);
	let theme = app.theme;
	let app_tasks = app.task_queue();

	let window_handle = app.create_window(Window::new(window_title, 1360, 820));
	let main_window = app.window_mut(window_handle).ok_or("Failed to get editor window")?;

	let tasks = main_window.task_queue();
	let (mut vp_bridge, vp_ctrl) = StudioViewportBridge::spawn(tasks.clone());
	let launch_options = Arc::new(Mutex::new(LaunchOptions::default()));

	editor::open_editor(
		main_window.tree_mut(),
		entry,
		launch_options,
		vp_ctrl,
		theme,
		tasks,
		app_tasks,
		Arc::new(projects::launch_hub),
	);

	app.set_on_pre_render(move |device, cmd_manager, window| {
		vp_bridge.poll(device, cmd_manager, window);
	});

	app.run().map_err(|e| format!("Application error: {e}"))?;
	Ok(())
}


#[cfg(test)]
mod tests {
	use super::*;
	use crate::viewport_renderer::ViewportController;
	use nimbus::core::{TaskQueue, UiTree};

	#[test]
	fn test_editor_opens_real_scene() {
		{
			let mut reg = WidgetRegistry::global().write().unwrap();
			nimbus::ui::register_widgets(&mut reg);
			nimbus::ext::dock::register_widgets(&mut reg);
			nimbus::ext::gizmo::register_widgets(&mut reg);
			nimbus::ext::inspector::register_widgets(&mut reg);
		}

		let monet = Monet::new(
			Color::from_oklch(0.675, 0.138, 65.0),
			Color::from_oklch(0.563, 0.038, 65.0),
			Color::from_oklch(0.517, 0.052, 300.0),
			true,
		);
		let theme = Theme {
			elevation: ElevationTokens::default(),
			radius: RadiusTokens::default(),
			stroke: StrokeTokens::default(),
			monet,
		};

		let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
		let workspace_root = manifest_dir.parent().unwrap().parent().unwrap();
		let discovered = projects::discover_scenes(workspace_root);
		let entry = discovered
			.into_iter()
			.find(|s| s.display_path.ends_with("physics_cubes.mscene.ron"))
			.expect("physics_cubes.mscene.ron should be discovered");

		let mut tree = UiTree::new();
		let tasks = tree.task_queue();
		let app_tasks = TaskQueue::new();
		let opts = Arc::new(Mutex::new(LaunchOptions::default()));
		let vp_ctrl = ViewportController::new_dummy();

		editor::open_editor(&mut tree, entry, opts, vp_ctrl, theme, tasks, app_tasks, Arc::new(|| {}));

		assert!(!tree.roots.is_empty(), "Editor root should be mounted");
	}
}
