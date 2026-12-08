// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use nimbus::core::{Anchor, MethodTable, ObjectID, TaskQueue, UiTree};
use nimbus::math::Color;
use nimbus::theme::{DColor, MonetRole, Theme};
use nimbus::ui::{Button, ButtonVariant, Card, HBox, Spacer, Text, Toast, ToastKind, VBox};

use crate::projects::{self, LaunchOptions, RecentProjectEntry, RecentProjectsRegistry};


#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WelcomeTab {
	Projects,
	NewProject,
}

#[derive(Clone, Copy)]
pub(crate) struct WelcomeIds {
	pub nav_projects: ObjectID,
	pub nav_new_scene: ObjectID,
	pub page_projects: ObjectID,
	pub page_new_scene: ObjectID,
	pub scene_list: ObjectID,
	pub create_status: ObjectID,
}

pub(crate) struct HubState {
	pub ids: Option<WelcomeIds>,
	pub launch_options: Arc<Mutex<LaunchOptions>>,
	pub project_name: String,
	pub project_path: String,
	pub project_desc: String,
	pub project_no_git: bool,
	pub search_query: String,
	pub project_cards: Vec<(ObjectID, RecentProjectEntry)>,
	pub registry_path: PathBuf,
	pub cwd: PathBuf,
	pub on_open_scene: Arc<dyn Fn(PathBuf) + Send + Sync>,
}

impl HubState {
	pub fn new(cwd: PathBuf, on_open_scene: Arc<dyn Fn(PathBuf) + Send + Sync>) -> Self {
		let registry_path = RecentProjectsRegistry::default_file_path(&cwd);
		Self {
			ids: None,
			launch_options: Arc::new(Mutex::new(LaunchOptions::default())),
			project_name: "my_mochi_game".to_string(),
			project_path: "./projects/my_mochi_game".to_string(),
			project_desc: "Mochi 3D Engine projesi".to_string(),
			project_no_git: false,
			search_query: String::new(),
			project_cards: Vec::new(),
			registry_path,
			cwd,
			on_open_scene,
		}
	}
}


fn clear_tree_roots(tree: &mut UiTree) {
	let roots = tree.roots.clone();
	for root_id in roots {
		tree.remove(root_id);
	}
	tree.needs_layout = true;
	tree.needs_redraw = true;
}


pub fn mount_welcome(
	tree: &mut UiTree,
	cwd: PathBuf,
	theme: Theme,
	tasks: &TaskQueue,
	on_open_scene: Arc<dyn Fn(PathBuf) + Send + Sync>,
) -> Result<(), String> {
	let state = Arc::new(Mutex::new(HubState::new(cwd, on_open_scene)));
	let methods = build_method_table(Arc::clone(&state), tasks.clone());

	clear_tree_roots(tree);
	let qdl_scene = nimbus::qdl::load_into_tree(include_str!("../../design/welcome.qdl"), tree, &theme, &methods)
		.map_err(|e| format!("Failed to parse welcome.qdl: {e}"))?;

	let ids = extract_welcome_ids(&qdl_scene)?;
	state.lock().unwrap().ids = Some(ids);

	reload_scene_lists(tree, &state, tasks);
	Ok(())
}


pub(crate) fn extract_welcome_ids(scene: &nimbus::qdl::QdlScene) -> Result<WelcomeIds, String> {
	let get = |name: &str| {
		scene
			.find(name)
			.ok_or_else(|| format!("welcome.qdl içinde '{name}' düğümü bulunamadı"))
	};

	Ok(WelcomeIds {
		nav_projects: get("nav_projects")?,
		nav_new_scene: get("nav_new_scene")?,
		page_projects: get("page_projects")?,
		page_new_scene: get("page_new_scene")?,
		scene_list: get("scene_list")?,
		create_status: get("create_status")?,
	})
}


pub(crate) fn build_method_table(state: Arc<Mutex<HubState>>, tasks: TaskQueue) -> MethodTable {
	let mut methods = MethodTable::new();

	for (name, tab) in [("NavProjects", WelcomeTab::Projects), ("NavNewScene", WelcomeTab::NewProject)] {
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register(name, move || {
			if let Some(ids) = state.lock().unwrap().ids {
				tasks.push_tree(move |tree| switch_tab(tree, ids, tab));
			}
		});
	}

	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("RefreshScenes", move || {
			let state = Arc::clone(&state);
			let tasks_inner = tasks.clone();
			tasks.push_tree(move |tree| {
				reload_scene_lists(tree, &state, &tasks_inner);
			});
		});
	}

	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("OnSearchChanged", move |query: String| {
			let cards: Vec<(ObjectID, bool)> = {
				let mut guard = state.lock().unwrap();
				guard.search_query = query;
				let needle = guard.search_query.trim().to_lowercase();
				guard
					.project_cards
					.iter()
					.map(|(id, entry)| {
						let visible =
							needle.is_empty() || entry.name.to_lowercase().contains(&needle) || entry.path_or_uri.to_lowercase().contains(&needle);
						(*id, visible)
					})
					.collect()
			};

			tasks.push_tree(move |tree| {
				for (id, visible) in cards {
					tree.set_visible(id, visible);
				}
			});
		});
	}

	{
		let state = Arc::clone(&state);
		methods.register("OnProjectNameChanged", move |val: String| {
			state.lock().unwrap().project_name = val;
		});
	}
	{
		let state = Arc::clone(&state);
		methods.register("OnProjectPathChanged", move |val: String| {
			state.lock().unwrap().project_path = val;
		});
	}
	{
		let state = Arc::clone(&state);
		methods.register("OnProjectDescChanged", move |val: String| {
			state.lock().unwrap().project_desc = val;
		});
	}
	{
		let state = Arc::clone(&state);
		methods.register("OnNoGitChanged", move |checked: bool| {
			state.lock().unwrap().project_no_git = checked;
		});
	}
	{
		let state = Arc::clone(&state);
		let tasks = tasks.clone();
		methods.register("CreateProject", move || {
			let (cwd, registry_path, path, name, desc, no_git, ids) = {
				let guard = state.lock().unwrap();
				(
					guard.cwd.clone(),
					guard.registry_path.clone(),
					guard.project_path.clone(),
					guard.project_name.clone(),
					guard.project_desc.clone(),
					guard.project_no_git,
					guard.ids,
				)
			};

			let result = projects::create_and_register_project(&cwd, &registry_path, &path, &name, &desc, no_git);
			let state_clone = Arc::clone(&state);
			let tasks_inner = tasks.clone();

			if let Some(ids) = ids {
				tasks.push_tree(move |tree| {
					let (toast_title, toast_kind, msg, color, ok) = match result {
						Ok(ok_msg) => (
							"Proje Oluşturuldu",
							ToastKind::Success,
							ok_msg,
							DColor::from(MonetRole::Primary),
							true,
						),
						Err(err_msg) => ("Proje Hatası", ToastKind::Error, err_msg, DColor::from(MonetRole::Error), false),
					};

					Toast::builder().title(toast_title).message(msg.clone()).kind(toast_kind).show(tree);

					if let Some(status_text) = tree.get_widget_mut::<Text>(ids.create_status) {
						status_text.text = msg;
						status_text.color = Some(color);
						tree.needs_layout = true;
						tree.needs_redraw = true;
					}

					if ok {
						reload_scene_lists(tree, &state_clone, &tasks_inner);
					}
				});
			}
		});
	}

	methods
}


pub(crate) fn switch_tab(tree: &mut UiTree, ids: WelcomeIds, active: WelcomeTab) {
	let tabs = [
		(WelcomeTab::Projects, ids.nav_projects, ids.page_projects),
		(WelcomeTab::NewProject, ids.nav_new_scene, ids.page_new_scene),
	];

	for (tab, nav_id, page_id) in tabs {
		let is_active = tab == active;
		tree.set_visible(page_id, is_active);
		if let Some(btn) = tree.get_widget_mut::<Button>(nav_id) {
			btn.variant = if is_active { ButtonVariant::Tonal } else { ButtonVariant::Outlined };
		}
	}

	tree.needs_layout = true;
	tree.needs_redraw = true;
}


fn clear_children(tree: &mut UiTree, parent_id: ObjectID) {
	let children = tree.nodes.get(parent_id).map(|n| n.children.clone()).unwrap_or_default();
	for child_id in children {
		tree.remove(child_id);
	}
}


pub(crate) fn reload_scene_lists(tree: &mut UiTree, state: &Arc<Mutex<HubState>>, tasks: &TaskQueue) {
	let (ids, registry_path, needle) = {
		let guard = state.lock().unwrap();
		match guard.ids {
			Some(ids) => (ids, guard.registry_path.clone(), guard.search_query.trim().to_lowercase()),
			None => return,
		}
	};

	let mut reg = RecentProjectsRegistry::load(&registry_path);
	reg.sort();

	clear_children(tree, ids.scene_list);
	let created_cards = populate_project_cards(tree, ids.scene_list, &reg.projects, state, tasks);

	for (card_id, entry) in &created_cards {
		let visible = needle.is_empty() || entry.name.to_lowercase().contains(&needle) || entry.path_or_uri.to_lowercase().contains(&needle);
		tree.set_visible(*card_id, visible);
	}

	state.lock().unwrap().project_cards = created_cards;
	tree.needs_layout = true;
	tree.needs_redraw = true;
}


fn populate_project_cards(
	tree: &mut UiTree,
	list_id: ObjectID,
	entries: &[RecentProjectEntry],
	state: &Arc<Mutex<HubState>>,
	tasks: &TaskQueue,
) -> Vec<(ObjectID, RecentProjectEntry)> {
	let mut cards = Vec::with_capacity(entries.len());

	// Top bar: "Var Olan Projeyi Aç (Dizin Seçici)"
	let bar_id = tree.insert_child(list_id, HBox::builder().spacing(8.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(bar_id, Some(Anchor::TopFill));
	let bar_spacer = tree.insert_child(bar_id, Spacer::default());
	tree.set_anchor(bar_spacer, Some(Anchor::Fill));

	let open_state = Arc::clone(state);
	let open_tasks = tasks.clone();
	tree.insert_child(
		bar_id,
		Button::builder()
			.text("Var Olan Projeyi Aç...")
			.variant(ButtonVariant::Tonal)
			.on_click(move || {
				if let Some(dir) = projects::pick_existing_project_folder() {
					let reg_path = open_state.lock().unwrap().registry_path.clone();
					let mut reg = RecentProjectsRegistry::load(&reg_path);
					let ok = if dir.join("mochi.ron").is_file() {
						let _ = reg.add_or_touch(&dir);
						let _ = reg.save(&reg_path);
						true
					} else {
						false
					};
					let st = Arc::clone(&open_state);
					let tk = open_tasks.clone();
					open_tasks.push_tree(move |tree| {
						if ok {
							reload_scene_lists(tree, &st, &tk);
						} else {
							Toast::builder()
								.title("Geçersiz Proje")
								.message("Seçilen klasörde mochi.ron bulunamadı.")
								.kind(ToastKind::Error)
								.show(tree);
						}
					});
				}
			})
			.build(),
	);

	if entries.is_empty() {
		let card_id = tree.insert_child(
			list_id,
			Card::builder()
				.paddings(16.0)
				.corner_radius(12.0)
				.color(DColor::from(MonetRole::SurfaceContainerHigh))
				.build(),
		);
		tree.set_anchor(card_id, Some(Anchor::TopFill));

		let vbox_id = tree.insert_child(card_id, VBox::builder().spacing(6.0).color(Color::TRANSPARENT).build());

		tree.insert_child(
			vbox_id,
			Text::builder()
				.text("Henüz kayıtlı proje yok")
				.font_size(16.0)
				.color(DColor::from(MonetRole::Primary))
				.build(),
		);
		tree.insert_child(
			vbox_id,
			Text::builder()
				.text("Yukarıdan var olan bir proje klasörü açabilir veya 'Yeni Proje' sekmesinden yeni bir proje oluşturabilirsiniz.")
				.font_size(13.0)
				.color(DColor::from(MonetRole::OnSurfaceVariant))
				.build(),
		);
		return cards;
	}

	for entry in entries {
		let missing = entry.is_missing();
		let card_id = tree.insert_child(
			list_id,
			Card::builder()
				.paddings(16.0)
				.corner_radius(12.0)
				.color(DColor::from(MonetRole::SurfaceContainerHigh))
				.build(),
		);
		tree.set_anchor(card_id, Some(Anchor::TopFill));

		let vbox_id = tree.insert_child(card_id, VBox::builder().spacing(6.0).color(Color::TRANSPARENT).build());
		tree.set_anchor(vbox_id, Some(Anchor::TopFill));

		let title_text = match (entry.pinned, missing) {
			(true, true) => format!("[Sabitli] {} (Diskte Bulunamadı)", entry.name),
			(true, false) => format!("[Sabitli] {}", entry.name),
			(false, true) => format!("{} (Diskte Bulunamadı)", entry.name),
			(false, false) => entry.name.clone(),
		};
		tree.insert_child(
			vbox_id,
			Text::builder()
				.text(title_text)
				.font_size(16.0)
				.color(DColor::from(if missing { MonetRole::Error } else { MonetRole::Primary }))
				.build(),
		);

		tree.insert_child(
			vbox_id,
			Text::builder()
				.text(format!("{}  •  Mochi v{}", entry.path_or_uri, entry.engine_version))
				.font_size(12.0)
				.color(DColor::from(MonetRole::OnSurfaceVariant))
				.build(),
		);

		let actions_row = tree.insert_child(vbox_id, HBox::builder().spacing(8.0).color(Color::TRANSPARENT).build());
		tree.set_anchor(actions_row, Some(Anchor::TopFill));

		// Pin / Unpin
		let pin_key = entry.path_or_uri.clone();
		let pin_state = Arc::clone(state);
		let pin_tasks = tasks.clone();
		tree.insert_child(
			actions_row,
			Button::builder()
				.text(if entry.pinned { "Sabitlemeyi Kaldır" } else { "Sabitle" })
				.variant(ButtonVariant::Outlined)
				.on_click(move || {
					let reg_path = pin_state.lock().unwrap().registry_path.clone();
					let mut reg = RecentProjectsRegistry::load(&reg_path);
					reg.toggle_pin(&pin_key);
					let _ = reg.save(&reg_path);
					let st = Arc::clone(&pin_state);
					let tk = pin_tasks.clone();
					pin_tasks.push_tree(move |tree| reload_scene_lists(tree, &st, &tk));
				})
				.build(),
		);

		// Remove from list
		let rem_key = entry.path_or_uri.clone();
		let rem_state = Arc::clone(state);
		let rem_tasks = tasks.clone();
		tree.insert_child(
			actions_row,
			Button::builder()
				.text("Kaldır")
				.variant(ButtonVariant::Outlined)
				.on_click(move || {
					let reg_path = rem_state.lock().unwrap().registry_path.clone();
					let mut reg = RecentProjectsRegistry::load(&reg_path);
					reg.remove(&rem_key);
					let _ = reg.save(&reg_path);
					let st = Arc::clone(&rem_state);
					let tk = rem_tasks.clone();
					rem_tasks.push_tree(move |tree| reload_scene_lists(tree, &st, &tk));
				})
				.build(),
		);

		let spacer_id = tree.insert_child(actions_row, Spacer::default());
		tree.set_anchor(spacer_id, Some(Anchor::Fill));

		if missing {
			let relink_key = entry.path_or_uri.clone();
			let relink_state = Arc::clone(state);
			let relink_tasks = tasks.clone();
			tree.insert_child(
				actions_row,
				Button::builder()
					.text("Yeniden Bağla")
					.variant(ButtonVariant::Tonal)
					.on_click(move || {
						if let Some(new_dir) = projects::pick_existing_project_folder() {
							let reg_path = relink_state.lock().unwrap().registry_path.clone();
							let mut reg = RecentProjectsRegistry::load(&reg_path);
							let res = reg.relink(&relink_key, &new_dir).and_then(|_| reg.save(&reg_path));
							let st = Arc::clone(&relink_state);
							let tk = relink_tasks.clone();
							relink_tasks.push_tree(move |tree| match res {
								Ok(()) => reload_scene_lists(tree, &st, &tk),
								Err(e) => {
									Toast::builder()
										.title("Bağlantı Hatası")
										.message(e)
										.kind(ToastKind::Error)
										.show(tree);
								}
							});
						}
					})
					.build(),
			);
		} else if let Some(scene_entry) = entry.primary_scene() {
			let run_entry = scene_entry.clone();
			let run_state = Arc::clone(state);
			tree.insert_child(
				actions_row,
				Button::builder()
					.text("Çalıştır")
					.variant(ButtonVariant::Outlined)
					.on_click(move || {
						let opts = run_state.lock().unwrap().launch_options.lock().unwrap().clone();
						projects::launch_scene(&run_entry, &opts);
					})
					.build(),
			);

			let edit_scene_path = scene_entry.scene_path.clone();
			let touch_dir = scene_entry.project_dir.clone();
			let touch_state = Arc::clone(state);
			let on_open_scene = Arc::clone(&state.lock().unwrap().on_open_scene);
			tree.insert_child(
				actions_row,
				Button::builder()
					.text("Editör")
					.variant(ButtonVariant::Tonal)
					.on_click(move || {
						let reg_path = touch_state.lock().unwrap().registry_path.clone();
						let mut reg = RecentProjectsRegistry::load(&reg_path);
						let _ = reg.add_or_touch(&touch_dir);
						let _ = reg.save(&reg_path);
						on_open_scene(edit_scene_path.clone());
					})
					.build(),
			);
		}

		cards.push((card_id, entry.clone()));
	}

	cards
}
