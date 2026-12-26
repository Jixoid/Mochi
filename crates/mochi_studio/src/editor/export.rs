// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! The Export dialog: a platform, its settings and the log of `mochi export`, which runs as its own process.


use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use mochi::project::{ProjectConfig, check_package_id};
use nimbus::core::{Anchor, ObjectID, TaskQueue, UiTree};
use nimbus::ext::inspector::{PageEntry, PageList};
use nimbus::math::Color;
use nimbus::theme::{DColor, MonetRole};
use nimbus::ui::{Button, ButtonVariant, Edit, SpinBox, Switch, Text, TextArea, Toast, ToastKind, VBox};

use super::asset_browser::reveal_in_file_manager;
use super::commands::refuse;
use super::console::push_console_log;
use super::inspector::fields::insert_label;
use super::project_settings::{insert_choice, insert_footer_note, insert_row};
use super::sheet::{insert_page, open_sheet};
use super::state::EditorState;
use super::viewport::update_header_and_status;
use crate::projects;


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Platform {
	Linux,
	Windows,
	Android,
}

const PLATFORMS: [Platform; 3] = [Platform::Linux, Platform::Windows, Platform::Android];

impl Platform {
	fn name(self) -> &'static str {
		match self {
			Self::Linux => "Linux",
			Self::Windows => "Windows",
			Self::Android => "Android",
		}
	}

	/// Why this computer cannot export for the platform.
	fn unavailable(self) -> Option<String> {
		if self == Self::Android || self.name().eq_ignore_ascii_case(std::env::consts::OS) {
			return None;
		}
		let name = self.name();
		Some(format!("Scripts become native code, so a game for {name} is exported from Studio on {name}."))
	}

	fn target(self) -> &'static str {
		if self == Self::Android { "android" } else { "desktop" }
	}

	fn output(self, config: &ProjectConfig) -> String {
		if self == Self::Android { config.android_output() } else { config.desktop_output() }
	}
}

/// What stops the project from being exported.
fn check(project: &Path, config: &ProjectConfig, platform: Platform) -> Result<(), String> {
	let start = config.scene.start_scene.trim();
	if start.is_empty() {
		return Err("The project has no start scene; set one in Project Settings".into());
	}
	if ![start.to_string(), format!("{start}.ron")].iter().any(|s| project.join(s).is_file()) {
		return Err(format!("The start scene {start} does not exist"));
	}
	if platform != Platform::Android {
		return Ok(());
	}
	if !config.android_output().ends_with(".apk") {
		return Err("The output for Android is a file that ends with .apk".into());
	}
	check_package_id(&config.android_package_id())?;
	if let Some(keystore) = config.android_keystore(project) {
		if !keystore.is_file() {
			return Err(format!("The keystore {} does not exist", keystore.display()));
		}
		if config.export.android.key_alias.trim().is_empty() {
			return Err("The key alias is empty; it names the key in the keystore".into());
		}
	}
	Ok(())
}


/// The widgets that show a [`Job`].
#[derive(Clone, Copy)]
struct View {
	log: ObjectID,
	status: ObjectID,
	export: ObjectID,
	stop: ObjectID,
	show: ObjectID,
}

/// An export that runs or ran. It goes on when the dialog is closed.
pub struct Job {
	output: PathBuf,
	log: Mutex<String>,
	/// The process, while it runs.
	pid: Mutex<Option<u32>>,
	is_stopped: AtomicBool,
	result: Mutex<Option<Result<(), String>>>,
	view: Mutex<Option<View>>,
	will_refresh: AtomicBool,
}

impl Job {
	fn is_running(&self) -> bool {
		self.result.lock().unwrap().is_none()
	}

	fn write(self: &Arc<Self>, tasks: &TaskQueue, line: &str) {
		let line = plain(line);
		if line.trim().is_empty() {
			return;
		}
		let mut log = self.log.lock().unwrap();
		if !log.is_empty() {
			log.push('\n');
		}
		log.push_str(&line);
		drop(log);
		self.refresh_soon(tasks);
	}

	fn refresh_soon(self: &Arc<Self>, tasks: &TaskQueue) {
		if !self.will_refresh.swap(true, Ordering::AcqRel) {
			let job = Arc::clone(self);
			tasks.push_tree(move |tree| {
				job.will_refresh.store(false, Ordering::Release);
				job.refresh(tree);
			});
		}
	}

	fn refresh(&self, tree: &mut UiTree) {
		let Some(view) = *self.view.lock().unwrap() else { return };
		if let Some(area) = tree.get_widget_mut::<TextArea>(view.log) {
			let follow = area.is_at_end();
			area.set_text(self.log.lock().unwrap().as_str());
			if follow {
				area.scroll_to_end();
			}
		}
		let result = self.result.lock().unwrap().clone();
		if let Some(status) = tree.get_widget_mut::<Text>(view.status) {
			(status.text, status.color) = match &result {
				None => ("Exporting...".into(), Some(DColor::from(MonetRole::OnSurface))),
				Some(Ok(())) => ("Exported".into(), Some(DColor::from(MonetRole::Primary))),
				Some(Err(e)) => (e.clone(), Some(DColor::from(MonetRole::Error))),
			};
		}
		// It stays in its place, so that a second click does not hit another button.
		if let Some(export) = tree.get_widget_mut::<Button>(view.export) {
			(export.label, export.variant) =
				if result.is_some() { ("Export".into(), ButtonVariant::Filled) } else { ("Exporting".into(), ButtonVariant::Tonal) };
		}
		tree.set_visible(view.stop, result.is_none());
		tree.set_visible(view.show, matches!(result, Some(Ok(()))));
		tree.needs_layout = true;
		tree.needs_redraw = true;
	}

	/// Ends the process and all it started.
	fn stop(&self) {
		let Some(pid) = *self.pid.lock().unwrap() else { return };
		self.is_stopped.store(true, Ordering::Release);
		projects::stop_group(pid);
	}

	fn run(self: &Arc<Self>, tasks: &TaskQueue, mut command: std::process::Command) -> Result<(), String> {
		let mut child = command.spawn().map_err(|e| format!("Cannot run the `mochi` tool: {e}"))?;
		*self.pid.lock().unwrap() = Some(child.id());
		let pipes: [Option<Box<dyn Read + Send>>; 2] = [
			child.stdout.take().map(|pipe| Box::new(pipe) as _),
			child.stderr.take().map(|pipe| Box::new(pipe) as _),
		];
		let readers = pipes.into_iter().flatten().map(|pipe| {
			let (job, tasks) = (Arc::clone(self), tasks.clone());
			std::thread::spawn(move || {
				for line in BufReader::new(pipe).split(b'\n').map_while(Result::ok) {
					job.write(&tasks, &String::from_utf8_lossy(&line));
				}
			})
		});
		for reader in readers.collect::<Vec<_>>() {
			let _ = reader.join();
		}
		let status = child.wait();
		*self.pid.lock().unwrap() = None;
		if self.is_stopped.load(Ordering::Acquire) {
			return Err("Stopped".into());
		}
		match status {
			Ok(status) if status.success() => Ok(()),
			Ok(_) => Err("The export failed; the log tells why".into()),
			Err(e) => Err(e.to_string()),
		}
	}
}

/// Without the escape sequences that color text in a terminal.
fn plain(line: &str) -> String {
	let mut out = String::with_capacity(line.len());
	let mut chars = line.chars();
	while let Some(c) = chars.next() {
		match c {
			'\x1b' => while chars.next().is_some_and(|c| !c.is_ascii_alphabetic()) {},
			'\r' => {}
			_ => out.push(c),
		}
	}
	out
}


/// The passwords of the keystore. They are asked for each time and never written.
#[derive(Default)]
struct Passwords {
	keystore: String,
	key: String,
}

struct Exporter {
	state: Arc<Mutex<EditorState>>,
	tasks: TaskQueue,
	project: PathBuf,
	draft: Arc<Mutex<ProjectConfig>>,
	passwords: Arc<Mutex<Passwords>>,
	force: Arc<AtomicBool>,
	platform: Mutex<Platform>,
	pages: Mutex<[Option<ObjectID>; PLATFORMS.len()]>,
	parent: ObjectID,
	view: View,
}

pub fn open_export(tree: &mut UiTree, state: &Arc<Mutex<EditorState>>, tasks: &TaskQueue) {
	if cfg!(target_os = "android") {
		return refuse(state, tasks, "Games are exported from Studio on a desktop");
	}
	let (config, project, last) = {
		let guard = state.lock().unwrap();
		if let Err(e) = guard.session.local_files() {
			drop(guard);
			return refuse(state, tasks, e);
		}
		(guard.project_config.clone(), guard.entry.project_dir.clone(), guard.export.clone())
	};
	let draft = Arc::new(Mutex::new(config));
	let save = {
		let (state, tasks, project, draft) = (Arc::clone(state), tasks.clone(), project.clone(), Arc::clone(&draft));
		move || {
			save(&state, &project, &draft).inspect_err(|e| refuse(&state, &tasks, e.clone()))
		}
	};
	let save_closed = save.clone();
	let Some(sheet) = open_sheet(tree, tasks, "Export", move || {
		let _ = save_closed();
	}) else {
		return;
	};

	let settings = tree.insert_child(sheet.page, VBox::builder().color(Color::TRANSPARENT).build());
	tree.set_anchor(settings, Some(Anchor::Fill));
	let log_box = tree.insert_child(sheet.page, VBox::builder().height(190.0).color(Color::TRANSPARENT).build());
	tree.set_anchor(log_box, Some(Anchor::BottomFill));
	let log = TextArea::builder().placeholder("The log of the export").read_only(true).font_size(12.0);
	let log = tree.insert_child(log_box, log.build());
	tree.set_anchor(log, Some(Anchor::Fill));

	let status = insert_footer_note(tree, sheet.footer, "Only saved files are exported.");
	let button = |text: &str, variant: ButtonVariant| Button::builder().text(text).variant(variant);
	let current = Arc::clone(state);
	let show = button("Show the Files", ButtonVariant::Tonal).on_click(move || {
		if let Some(job) = &current.lock().unwrap().export {
			reveal_in_file_manager(&job.output);
		}
	});
	let show = tree.insert_child(sheet.footer, show.build());
	let current = Arc::clone(state);
	let stop = button("Stop", ButtonVariant::Outlined).on_click(move || {
		if let Some(job) = &current.lock().unwrap().export {
			job.stop();
		}
	});
	let stop = tree.insert_child(sheet.footer, stop.build());
	let (close, save_closed) = (Arc::clone(&sheet.close), save.clone());
	let close = button("Close", ButtonVariant::Outlined).on_click(move || {
		if save_closed().is_ok() {
			close();
		}
	});
	tree.insert_child(sheet.footer, close.build());
	let export_slot: Arc<Mutex<Option<Arc<Exporter>>>> = Arc::default();
	let slot = Arc::clone(&export_slot);
	let export = button("Export", ButtonVariant::Filled).on_click(move || {
		let exporter = slot.lock().unwrap().clone();
		if let Some(exporter) = exporter
			&& save().is_ok()
		{
			exporter.start();
		}
	});
	let export = tree.insert_child(sheet.footer, export.build());
	tree.set_visible(stop, false);
	tree.set_visible(show, false);

	let view = View { log, status, export, stop, show };
	let first = PLATFORMS.iter().position(|p| p.unavailable().is_none()).unwrap_or(0);
	let exporter = Arc::new(Exporter {
		state: Arc::clone(state),
		tasks: tasks.clone(),
		project,
		draft,
		passwords: Arc::default(),
		force: Arc::default(),
		platform: Mutex::new(PLATFORMS[first]),
		pages: Mutex::default(),
		parent: settings,
		view,
	});
	*export_slot.lock().unwrap() = Some(Arc::clone(&exporter));

	let entries = PLATFORMS.iter().enumerate().map(|(i, platform)| match platform.unavailable() {
		None => PageEntry::Page(i, platform.name().to_string()),
		Some(_) => PageEntry::Dim(i, platform.name().to_string()),
	});
	let entries = std::iter::once(PageEntry::Heading("Platform".into())).chain(entries).collect();
	let (shown, own) = (Arc::clone(&exporter), tasks.clone());
	let index = PageList::new(entries, first, move |page| {
		let shown = Arc::clone(&shown);
		own.push_tree(move |tree| shown.show(tree, page));
	});
	let index = tree.insert_child(sheet.side, index);
	tree.set_anchor(index, Some(Anchor::TopFill));
	exporter.show(tree, first);
	if let Some(job) = last {
		*job.view.lock().unwrap() = Some(view);
		job.refresh(tree);
	}
}

/// Writes the changed settings to `mochi.ron`.
fn save(state: &Arc<Mutex<EditorState>>, project: &Path, draft: &Mutex<ProjectConfig>) -> Result<(), String> {
	let mut guard = state.lock().unwrap();
	let new = draft.lock().unwrap().export.clone();
	if guard.project_config.export == new {
		return Ok(());
	}
	let config = ProjectConfig { export: new, ..guard.project_config.clone() };
	config.save_to_file(&project.join("mochi.ron").to_string_lossy())?;
	guard.project_config = config;
	Ok(())
}

impl Exporter {
	fn show(self: &Arc<Self>, tree: &mut UiTree, page: usize) {
		*self.platform.lock().unwrap() = PLATFORMS[page];
		let mut pages = self.pages.lock().unwrap();
		for id in pages.iter().flatten() {
			tree.set_visible(*id, false);
		}
		let id = *pages[page].get_or_insert_with(|| {
			let body = insert_page(tree, self.parent);
			match PLATFORMS[page].unavailable() {
				Some(reason) => insert_label(tree, body, &reason),
				None if PLATFORMS[page] == Platform::Android => self.build_android(tree, body),
				None => self.build_desktop(tree, body),
			}
			body
		});
		tree.set_visible(id, true);
		tree.needs_layout = true;
		tree.needs_redraw = true;
	}

	fn text(&self, tree: &mut UiTree, body: ObjectID, (title, default): (&str, &str), value: &str, set: fn(&mut ProjectConfig, String)) {
		let draft = Arc::clone(&self.draft);
		let edit = Edit::builder().title(title).placeholder(default).text(value);
		insert_row(tree, body, edit.on_changed(move |text: String| set(&mut draft.lock().unwrap(), text)).build());
	}

	fn build_desktop(&self, tree: &mut UiTree, body: ObjectID) {
		let config = self.draft.lock().unwrap().clone();
		self.text(tree, body, ("Folder", &config.desktop_output()), &config.export.desktop.output, |c, text| c.export.desktop.output = text);
		insert_label(tree, body, "A folder with the game and all it needs, to zip and share.");
		self.insert_force(tree, body, "Compile everything again");
		self.insert_missing(tree, body, Platform::Linux);
	}

	fn build_android(&self, tree: &mut UiTree, body: ObjectID) {
		self.insert_missing(tree, body, Platform::Android);
		let config = self.draft.lock().unwrap().clone();
		let android = &config.export.android;
		self.text(tree, body, ("APK File", &config.android_output()), &android.output, |c, text| c.export.android.output = text);
		self.text(tree, body, ("Package Id", &config.android_package_id()), &android.package_id, |c, text| c.export.android.package_id = text);

		let mut abis = vec![("ARM64 (phones and tablets)", "arm64-v8a"), ("x86-64 (emulators)", "x86_64")];
		if !abis.iter().any(|(_, abi)| *abi == android.abi) {
			abis.push((&android.abi, &android.abi));
		}
		let selected = abis.iter().position(|(_, abi)| *abi == android.abi).unwrap_or(0);
		let abis = abis.into_iter().map(|(name, abi)| (name.to_string(), abi.to_string())).collect();
		let draft = Arc::clone(&self.draft);
		insert_choice(tree, body, "Processor (ABI)", abis, selected, move |abi| draft.lock().unwrap().export.android.abi = abi);

		type Set = fn(&mut ProjectConfig, u32);
		let numbers: [(&str, u32, i64, i64, Set); 2] = [
			("Oldest Android (API level)", android.min_api, 29, 40, |c, v| c.export.android.min_api = v),
			("Version Code (grows with each release)", android.version_code, 1, 2_100_000_000, |c, v| c.export.android.version_code = v),
		];
		for (title, value, least, most, set) in numbers {
			let draft = Arc::clone(&self.draft);
			let spin = SpinBox::builder().title(title).value(i64::from(value)).range(least, most);
			insert_row(tree, body, spin.on_changed(move |v: i64| set(&mut draft.lock().unwrap(), v as u32)).build());
		}

		let draft = Arc::clone(&self.draft);
		let driver = Switch::builder().text("Bring a graphics driver for Adreno 6xx and 7xx").checked(android.adreno_driver);
		insert_row(tree, body, driver.on_changed(move |on: bool| draft.lock().unwrap().export.android.adreno_driver = on).build());
		insert_label(tree, body, "Adds 9 MB. The game then also runs where the phone's own driver is too faulty for it.");

		insert_label(tree, body, "Signing: without a keystore the game gets a debug key, which is good for tests but not for stores.");
		self.text(tree, body, ("Keystore", "A .jks or .keystore file"), &android.keystore, |c, text| c.export.android.keystore = text);
		self.text(tree, body, ("Key Alias", ""), &android.key_alias, |c, text| c.export.android.key_alias = text);
		type SetPassword = fn(&mut Passwords, String);
		let fields: [(&str, &str, SetPassword); 2] =
			[("Keystore Password", "", |p, text| p.keystore = text), ("Key Password", "The same as the keystore's", |p, text| p.key = text)];
		for (title, default, set) in fields {
			let passwords = Arc::clone(&self.passwords);
			let edit = Edit::builder().title(title).placeholder(default).password(true);
			insert_row(tree, body, edit.on_changed(move |text: String| set(&mut passwords.lock().unwrap(), text)).build());
		}
		insert_label(tree, body, "Passwords are not saved.");
		self.insert_force(tree, body, "Compile everything again, the engine too");
	}

	fn insert_force(&self, tree: &mut UiTree, body: ObjectID, text: &str) {
		let force = Arc::clone(&self.force);
		let switch = Switch::builder().text(text).checked(force.load(Ordering::Acquire));
		insert_row(tree, body, switch.on_changed(move |on: bool| force.store(on, Ordering::Release)).build());
	}

	/// Tells what this computer lacks for the platform, once `mochi export --check` has looked.
	fn insert_missing(&self, tree: &mut UiTree, body: ObjectID, platform: Platform) {
		let list = tree.insert_child(body, VBox::builder().spacing(4.0).color(Color::TRANSPARENT).build());
		tree.set_anchor(list, Some(Anchor::TopFill));
		tree.set_visible(list, false);
		let mut command = projects::export_command(&self.project, platform.target());
		let tasks = self.tasks.clone();
		std::thread::spawn(move || {
			let missing = match command.arg("--check").stdin(Stdio::null()).output() {
				Ok(out) if out.status.success() => return,
				Ok(out) => format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)),
				Err(e) => format!("Cannot run the `mochi` tool: {e}"),
			};
			tasks.push_tree(move |tree| {
				for line in missing.lines().map(plain).filter(|line| !line.trim().is_empty()) {
					let line = Text::builder().text(line).font_size(12.0).color(DColor::from(MonetRole::Error));
					tree.insert_child(list, line.build());
				}
				tree.set_visible(list, true);
				tree.needs_layout = true;
				tree.needs_redraw = true;
			});
		});
	}

	fn start(&self) {
		if self.state.lock().unwrap().export.as_ref().is_some_and(|job| job.is_running()) {
			return;
		}
		let platform = *self.platform.lock().unwrap();
		let config = self.draft.lock().unwrap().clone();
		if let Err(e) = platform.unavailable().map_or_else(|| check(&self.project, &config, platform), Err) {
			let status = self.view.status;
			return self.tasks.push_tree(move |tree| {
				if let Some(status) = tree.get_widget_mut::<Text>(status) {
					(status.text, status.color) = (e, Some(DColor::from(MonetRole::Error)));
				}
				tree.needs_layout = true;
				tree.needs_redraw = true;
			});
		}
		let job = Arc::new(Job {
			output: self.project.join(platform.output(&config)),
			log: Mutex::default(),
			pid: Mutex::default(),
			is_stopped: AtomicBool::new(false),
			result: Mutex::default(),
			view: Mutex::new(Some(self.view)),
			will_refresh: AtomicBool::new(false),
		});
		self.state.lock().unwrap().export = Some(Arc::clone(&job));

		let mut command = projects::export_command(&self.project, platform.target());
		if self.force.load(Ordering::Acquire) {
			command.arg("--force");
		}
		{
			let passwords = self.passwords.lock().unwrap();
			command.env("MOCHI_KEYSTORE_PASSWORD", &passwords.keystore).env("MOCHI_KEY_PASSWORD", &passwords.key);
		}
		command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
		projects::start_group(&mut command);

		let (state, tasks) = (Arc::clone(&self.state), self.tasks.clone());
		job.refresh_soon(&tasks);
		std::thread::spawn(move || {
			let result = job.run(&tasks, command);
			*job.result.lock().unwrap() = Some(result.clone());
			job.refresh_soon(&tasks);
			tasks.push_tree(move |tree| {
				let (kind, level, title, message) = match result {
					Ok(()) => (ToastKind::Success, "EXPORT", "Exported", job.output.display().to_string()),
					Err(e) => (ToastKind::Error, "ERR", "Not Exported", e),
				};
				push_console_log(tree, &state, level, &format!("{title}: {message}"));
				update_header_and_status(tree, &state, Some(format!("{title}: {message}")));
				Toast::builder().title(title).message(message).kind(kind).show(tree);
			});
		});
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn projects_are_checked_before_an_export() {
		let dir = std::env::temp_dir().join(format!("mochi_export_test_{}", std::process::id()));
		std::fs::create_dir_all(dir.join("scenes")).unwrap();
		let mut config = ProjectConfig { name: "A Game".into(), ..Default::default() };
		config.scene.start_scene = "scenes/main.mscene".into();
		assert!(check(&dir, &config, Platform::Linux).unwrap_err().contains("does not exist"));
		std::fs::write(dir.join("scenes/main.mscene.ron"), "").unwrap();
		assert_eq!(check(&dir, &config, Platform::Linux), Ok(()));
		assert_eq!(check(&dir, &config, Platform::Android), Ok(()));

		config.export.android.keystore = "game.jks".into();
		assert_eq!(check(&dir, &config, Platform::Linux), Ok(()));
		assert!(check(&dir, &config, Platform::Android).unwrap_err().contains("keystore"));
		std::fs::write(dir.join("game.jks"), "").unwrap();
		assert!(check(&dir, &config, Platform::Android).unwrap_err().contains("alias"));
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[test]
	fn only_android_and_this_system_are_available() {
		let available = PLATFORMS.iter().filter(|p| p.unavailable().is_none()).count();
		assert_eq!(available, if cfg!(any(target_os = "linux", target_os = "windows")) { 2 } else { 1 });
	}

	#[test]
	fn logs_lose_their_colors() {
		assert_eq!(plain("\x1b[1m\x1b[32m   Compiling\x1b[39m\x1b[0m a.qw\r"), "   Compiling a.qw");
	}
}
