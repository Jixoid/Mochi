// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! The host: hosted projects, the scenes open in them, and everyone connected. Studio windows talk to it with
//! [`ClientMsg`]s and hear back through their outbox; MCP sessions call it directly.


use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use mochi_editor::{Actor, Committed, SceneDoc, SceneSession, SessionId, Tx, UserId};
use mochi_except::mochi_log;

use crate::config::{ProjectEntry, Role, UserConfig};
use crate::files::{FileIndex, base64_encode, checked_rel};
use crate::wire::{ClientMsg, HostMsg, Reply, SceneKey, Snapshot};


const TICK: Duration = Duration::from_millis(500);
/// File changes are looked for every this many ticks.
const FILE_SCAN_TICKS: u64 = 4;
const MAX_ACTIVITY: usize = 500;
const READ_ONLY: &str = "You can view this project but not change it";


struct Conn {
	actor: Actor,
	role: Role,
	/// `None` for MCP sessions, which ask rather than listen.
	out: Option<Sender<HostMsg>>,
	scenes: BTreeSet<SceneKey>,
	/// The scene an MCP session opened last.
	current: Option<SceneKey>,
}

struct Open {
	session: SceneSession,
	subscribers: BTreeSet<SessionId>,
}

#[derive(Default)]
struct State {
	conns: BTreeMap<SessionId, Conn>,
	scenes: BTreeMap<SceneKey, Open>,
	/// The scene a person looked at last.
	focus: Option<SceneKey>,
	activity: VecDeque<String>,
	files: BTreeMap<String, FileIndex>,
}

impl State {
	fn send(&self, to: SessionId, msg: HostMsg) {
		if let Some(out) = self.conns.get(&to).and_then(|c| c.out.as_ref()) {
			let _ = out.send(msg);
		}
	}

	fn broadcast(&self, key: &SceneKey, msg: &HostMsg) {
		if let Some(open) = self.scenes.get(key) {
			for s in &open.subscribers {
				self.send(*s, msg.clone());
			}
		}
	}

	fn log(&mut self, line: String) {
		if self.activity.len() >= MAX_ACTIVITY {
			self.activity.pop_front();
		}
		self.activity.push_back(line);
	}

	fn announce(&mut self, key: &SceneKey, committed: Committed, origin: Option<u64>) {
		let Some(open) = self.scenes.get(key) else { return };
		let msg = HostMsg::Changed {
			scene: key.clone(),
			version: committed.version,
			actor: committed.actor.clone(),
			label: committed.label.clone(),
			origin,
			ops: committed.ops,
			dirty: open.session.dirty(),
		};
		self.broadcast(key, &msg);
		self.log(format!("{}: {} ({})", committed.actor.label(), committed.label, key.path));
		self.flush_locks(key);
	}

	/// Sends the scene's locks when they changed.
	fn flush_locks(&mut self, key: &SceneKey) {
		let Some(open) = self.scenes.get_mut(key) else { return };
		if open.session.take_locks_changed() {
			let msg = HostMsg::Locks {
				scene: key.clone(),
				locks: open.session.locks(),
			};
			self.broadcast(key, &msg);
		}
	}

	fn flush_presence(&self, key: &SceneKey) {
		if let Some(open) = self.scenes.get(key) {
			let msg = HostMsg::Presence {
				scene: key.clone(),
				presence: open.session.presence(),
			};
			self.broadcast(key, &msg);
		}
	}
}


pub struct Host {
	projects: BTreeMap<String, PathBuf>,
	users: Vec<UserConfig>,
	state: Mutex<State>,
	next_session: AtomicU64,
	/// Whether agents may change files and run programs: only on the user's own machine.
	runs_programs: bool,
}

impl Host {
	/// A host inside a Studio, for the project on this machine.
	pub fn local(project: ProjectEntry, users: Vec<UserConfig>) -> Arc<Self> {
		Self::start(vec![project], users, true)
	}

	/// A host for the projects; checks expired locks and changed files on a thread while it lives.
	pub fn new(projects: Vec<ProjectEntry>, users: Vec<UserConfig>) -> Arc<Self> {
		Self::start(projects, users, false)
	}

	fn start(projects: Vec<ProjectEntry>, users: Vec<UserConfig>, runs_programs: bool) -> Arc<Self> {
		// A project opened from its own folder may come as the empty path, which names no folder to list.
		let absolute = |dir: PathBuf| dir.canonicalize().or_else(|_| Path::new(".").join(&dir).canonicalize()).unwrap_or(dir);
		let host = Arc::new(Self {
			projects: projects.into_iter().map(|p| (p.name, absolute(p.dir))).collect(),
			users,
			state: Mutex::new(State::default()),
			next_session: AtomicU64::new(1),
			runs_programs,
		});
		let weak = Arc::downgrade(&host);
		let _ = std::thread::Builder::new()
			.name("mochi-host-janitor".into())
			.spawn(move || janitor(weak));
		host
	}

	fn lock(&self) -> MutexGuard<'_, State> {
		self.state.lock().unwrap_or_else(|e| e.into_inner())
	}

	pub fn user_by_token(&self, token: &str) -> Option<&UserConfig> {
		self.users.iter().find(|u| mochi_mcp::same_token(&u.token, token))
	}

	pub fn user(&self, id: &UserId) -> Option<&UserConfig> {
		self.users.iter().find(|u| u.id == id.as_str())
	}

	pub fn projects(&self) -> Vec<String> {
		self.projects.keys().cloned().collect()
	}

	pub fn project_dir(&self, name: &str) -> Result<&Path, String> {
		self
			.projects
			.get(name)
			.map(PathBuf::as_path)
			.ok_or_else(|| format!("No project `{name}`"))
	}

	/// Starts a session for `user`; a Studio passes its outbox, which first gets [`HostMsg::Welcome`].
	pub fn connect(&self, user: &UserConfig, out: Option<Sender<HostMsg>>) -> Actor {
		let session = SessionId(self.next_session.fetch_add(1, Ordering::Relaxed));
		let actor = Actor::new(UserId::new(&user.id), user.kind, session, &user.name);
		if let Some(out) = &out {
			let _ = out.send(HostMsg::Welcome {
				actor: actor.clone(),
				projects: self.projects(),
			});
		}
		let mut state = self.lock();
		state.log(format!("{} connected", actor.label()));
		mochi_log!("{} connected (session {})", actor.label(), session.0);
		state.conns.insert(
			session,
			Conn {
				actor: actor.clone(),
				role: user.role,
				out,
				scenes: BTreeSet::new(),
				current: None,
			},
		);
		actor
	}

	/// Shows an agent under its client's name.
	pub fn rename(&self, session: SessionId, name: &str) {
		if let Some(conn) = self.lock().conns.get_mut(&session) {
			conn.actor.name = name.to_string();
		}
	}

	pub fn disconnect(&self, session: SessionId) {
		let mut state = self.lock();
		let Some(conn) = state.conns.remove(&session) else { return };
		let now = Instant::now();
		for key in &conn.scenes {
			if let Some(open) = state.scenes.get_mut(key) {
				open.subscribers.remove(&session);
				if open.session.leave(session, now) {
					state.flush_locks(key);
					state.flush_presence(key);
				}
			}
		}
		state.log(format!("{} disconnected", conn.actor.label()));
		mochi_log!("{} disconnected", conn.actor.label());
		drop_unused_scenes(&mut state);
	}

	pub fn handle(&self, session: SessionId, msg: ClientMsg) {
		let mut state = self.lock();
		let Some(conn) = state.conns.get(&session) else { return };
		let actor = conn.actor.clone();
		let editor = conn.role == Role::Editor;
		let now = Instant::now();
		match msg {
			ClientMsg::OpenScene { req, project, path } => {
				let result = self.open(&mut state, &actor, &project, path.as_deref()).map(|key| {
					if let Some(c) = state.conns.get_mut(&session) {
						c.scenes.insert(key.clone());
					}
					let open = state.scenes.get_mut(&key).expect("opened above");
					open.subscribers.insert(session);
					open.session.set_presence(&actor, None);
					let snapshot = snapshot(&key, &open.session);
					state.flush_presence(&key);
					Reply::Scene(snapshot)
				});
				state.send(session, HostMsg::Reply { req, result });
			}
			ClientMsg::CloseScene { scene } => {
				if let Some(c) = state.conns.get_mut(&session) {
					c.scenes.remove(&scene);
				}
				if let Some(open) = state.scenes.get_mut(&scene) {
					open.subscribers.remove(&session);
					if open.session.leave(session, now) {
						state.flush_locks(&scene);
						state.flush_presence(&scene);
					}
				}
				drop_unused_scenes(&mut state);
			}
			ClientMsg::Focus { scene } => {
				if state.scenes.contains_key(&scene) {
					state.focus = Some(scene);
				}
			}
			ClientMsg::Edit {
				req,
				scene,
				label,
				merge,
				ops,
			} => {
				let result = match state.scenes.get_mut(&scene) {
					_ if !editor => Err(READ_ONLY.to_string()),
					Some(open) => open.session.submit(&actor, &label, merge, &ops, now),
					None => Err("The scene is not open".into()),
				};
				match result {
					Ok(committed) => state.announce(&scene, committed, Some(req)),
					Err(e) => state.send(session, HostMsg::Reply { req, result: Err(e) }),
				}
			}
			ClientMsg::Undo { req, scene, redo } => {
				let result = match state.scenes.get_mut(&scene) {
					_ if !editor => Err(READ_ONLY.to_string()),
					Some(open) => open.session.undo(&actor, redo, now),
					None => Err("The scene is not open".into()),
				};
				match result {
					Ok(committed) => state.announce(&scene, committed, Some(req)),
					Err(e) => state.send(session, HostMsg::Reply { req, result: Err(e) }),
				}
			}
			ClientMsg::BeginStep { scene, label } => {
				if let Some(open) = state.scenes.get_mut(&scene) {
					open.session.begin_step(&actor, &label, now);
				}
			}
			ClientMsg::EndStep { scene } => {
				if let Some(open) = state.scenes.get_mut(&scene) {
					open.session.end_step(&actor, now);
				}
			}
			ClientMsg::CancelStep { scene } => {
				if let Some(committed) = state.scenes.get_mut(&scene).and_then(|o| o.session.cancel_step(&actor, now)) {
					state.announce(&scene, committed, None);
				}
			}
			ClientMsg::Save { req, scene } => {
				let result = match state.scenes.get_mut(&scene) {
					_ if !editor => Err(READ_ONLY.to_string()),
					Some(open) => open.session.save().map(|()| Reply::Done),
					None => Err("The scene is not open".into()),
				};
				if result.is_ok() {
					state.broadcast(
						&scene,
						&HostMsg::Saved {
							scene: scene.clone(),
							by: actor.clone(),
						},
					);
					state.log(format!("{}: saved {}", actor.label(), scene.path));
				}
				state.send(session, HostMsg::Reply { req, result });
			}
			ClientMsg::Select { scene, entity } => {
				if let Some(open) = state.scenes.get_mut(&scene) {
					open.session.set_presence(&actor, entity);
					state.flush_presence(&scene);
				}
			}
			ClientMsg::ListFiles { req, project } => {
				let result = self.project_dir(&project).map(|dir| {
					let index = state
						.files
						.entry(project.clone())
						.or_insert_with(|| FileIndex::new(dir.to_path_buf()));
					Reply::Files(index.scan().0)
				});
				state.send(session, HostMsg::Reply { req, result });
			}
			ClientMsg::ReadFile { req, project, path } => {
				let result = self.project_dir(&project).and_then(|dir| {
					let rel = checked_rel(&path)?;
					std::fs::read(dir.join(rel))
						.map(|b| Reply::File(base64_encode(&b)))
						.map_err(|e| format!("{rel}: {e}"))
				});
				state.send(session, HostMsg::Reply { req, result });
			}
		}
	}

	/// Loads the scene unless it is open.
	fn open(&self, state: &mut State, actor: &Actor, project: &str, path: Option<&str>) -> Result<SceneKey, String> {
		let dir = self.project_dir(project)?;
		let path = match path {
			Some(p) => checked_rel(p)?.to_string(),
			None => {
				let config = mochi_project::ProjectConfig::load(dir.join("mochi.ron"))?;
				config.scene.start_scene.trim_start_matches("./").to_string()
			}
		};
		if !(path.ends_with(".mscene.ron") || path.ends_with(".mprefab.ron")) {
			return Err(format!("`{path}` is not a scene or prefab"));
		}
		let key = SceneKey {
			project: project.to_string(),
			path,
		};
		if !state.scenes.contains_key(&key) {
			let doc = SceneDoc::load(dir, &key.path)?;
			state.scenes.insert(
				key.clone(),
				Open {
					session: SceneSession::new(doc),
					subscribers: BTreeSet::new(),
				},
			);
			state.log(format!("{} opened {}", actor.label(), key.path));
		}
		Ok(key)
	}


	// What the MCP tools use.

	/// The scene a tool works on: the one named, else the one the session opened last, else the one a person looked at
	/// last, else the only open one.
	pub(crate) fn resolve(&self, session: SessionId, project: Option<&str>, path: Option<&str>) -> Result<SceneKey, String> {
		let mut state = self.lock();
		let actor = state.conns.get(&session).map(|c| c.actor.clone()).ok_or("Not connected")?;
		let key = match path {
			Some(p) => {
				let project = match project {
					Some(name) => name.to_string(),
					None => self.only_project()?,
				};
				self.open(&mut state, &actor, &project, Some(p))?
			}
			None => {
				let conn = state.conns.get(&session).ok_or("Not connected")?;
				let only = (state.scenes.len() == 1).then(|| state.scenes.keys().next().cloned()).flatten();
				conn
					.current
					.clone()
					.filter(|k| state.scenes.contains_key(k))
					.or_else(|| state.focus.clone().filter(|k| state.scenes.contains_key(k)))
					.or(only)
					.ok_or("No scene is open: name one with `scene`, or open_scene")?
			}
		};
		let open = state.scenes.get_mut(&key).expect("resolved scenes are open");
		if !open.session.presence().iter().any(|p| p.actor.session == session) {
			open.session.set_presence(&actor, None);
			state.flush_presence(&key);
		}
		if let Some(c) = state.conns.get_mut(&session) {
			c.scenes.insert(key.clone());
		}
		Ok(key)
	}

	/// Checks that the session may change project files or run them.
	pub(crate) fn allow_programs(&self, session: SessionId) -> Result<(), String> {
		if !self.runs_programs {
			return Err("Only a Studio on your own machine writes files, compiles and runs; this is a server".into());
		}
		match self.lock().conns.get(&session) {
			Some(conn) if conn.role == Role::Editor => Ok(()),
			_ => Err(READ_ONLY.into()),
		}
	}

	pub(crate) fn only_project(&self) -> Result<String, String> {
		match self.projects.len() {
			1 => Ok(self.projects.keys().next().cloned().unwrap_or_default()),
			_ => Err(format!("Name the project: one of {}", self.projects().join(", "))),
		}
	}

	pub(crate) fn set_current(&self, session: SessionId, key: &SceneKey) {
		if let Some(c) = self.lock().conns.get_mut(&session) {
			c.current = Some(key.clone());
		}
	}

	pub(crate) fn read<R>(&self, key: &SceneKey, f: impl FnOnce(&mut SceneSession) -> R) -> Result<R, String> {
		let mut state = self.lock();
		let open = state.scenes.get_mut(key).ok_or("The scene is not open")?;
		Ok(f(&mut open.session))
	}

	pub(crate) fn edit<R>(
		&self,
		session: SessionId,
		key: &SceneKey,
		label: &str,
		f: impl FnOnce(&mut Tx) -> Result<R, String>,
	) -> Result<R, String> {
		let mut state = self.lock();
		let conn = state.conns.get(&session).ok_or("Not connected")?;
		if conn.role != Role::Editor {
			return Err(READ_ONLY.into());
		}
		let actor = conn.actor.clone();
		let open = state.scenes.get_mut(key).ok_or("The scene is not open")?;
		let (result, committed) = open.session.edit(&actor, label, None, Instant::now(), f)?;
		if let Some(committed) = committed {
			state.announce(key, committed, None);
		}
		Ok(result)
	}

	pub(crate) fn undo(&self, session: SessionId, key: &SceneKey, redo: bool) -> Result<String, String> {
		let mut state = self.lock();
		let actor = state.conns.get(&session).map(|c| c.actor.clone()).ok_or("Not connected")?;
		let open = state.scenes.get_mut(key).ok_or("The scene is not open")?;
		let committed = open.session.undo(&actor, redo, Instant::now())?;
		let label = committed.label.clone();
		state.announce(key, committed, None);
		Ok(label)
	}

	pub(crate) fn save(&self, session: SessionId, key: &SceneKey) -> Result<(), String> {
		let mut state = self.lock();
		let conn = state.conns.get(&session).ok_or("Not connected")?;
		if conn.role != Role::Editor {
			return Err(READ_ONLY.into());
		}
		let actor = conn.actor.clone();
		state.scenes.get_mut(key).ok_or("The scene is not open")?.session.save()?;
		state.broadcast(
			key,
			&HostMsg::Saved {
				scene: key.clone(),
				by: actor.clone(),
			},
		);
		state.log(format!("{}: saved {}", actor.label(), key.path));
		Ok(())
	}

	pub(crate) fn select(&self, session: SessionId, key: &SceneKey, entity: Option<String>) -> Result<(), String> {
		let mut state = self.lock();
		let actor = state.conns.get(&session).map(|c| c.actor.clone()).ok_or("Not connected")?;
		state
			.scenes
			.get_mut(key)
			.ok_or("The scene is not open")?
			.session
			.set_presence(&actor, entity);
		state.flush_presence(key);
		Ok(())
	}

	/// Open scenes with who is in them.
	pub(crate) fn open_scenes(&self) -> Vec<(SceneKey, bool, Vec<String>)> {
		self
			.lock()
			.scenes
			.iter()
			.map(|(k, o)| {
				(
					k.clone(),
					o.session.dirty(),
					o.session.presence().iter().map(|p| p.actor.label()).collect(),
				)
			})
			.collect()
	}

	pub(crate) fn activity(&self, limit: usize) -> Vec<String> {
		let state = self.lock();
		state
			.activity
			.iter()
			.skip(state.activity.len().saturating_sub(limit))
			.cloned()
			.collect()
	}
}


/// Scenes nobody has open and nothing unsaved are let go.
fn drop_unused_scenes(state: &mut State) {
	let in_use: BTreeSet<SceneKey> = state.conns.values().flat_map(|c| c.scenes.iter().cloned()).collect();
	state.scenes.retain(|k, o| in_use.contains(k) || o.session.dirty());
}

fn snapshot(key: &SceneKey, session: &SceneSession) -> Snapshot {
	Snapshot {
		scene: key.clone(),
		version: session.version(),
		text: session.doc().to_text(),
		dirty: session.dirty(),
		locks: session.locks(),
		presence: session.presence(),
	}
}

fn janitor(host: Weak<Host>) {
	let mut tick: u64 = 0;
	loop {
		std::thread::sleep(TICK);
		let Some(host) = host.upgrade() else { return };
		tick += 1;
		let mut state = host.lock();
		let now = Instant::now();
		let keys: Vec<SceneKey> = state.scenes.keys().cloned().collect();
		for key in &keys {
			if let Some(open) = state.scenes.get_mut(key) {
				open.session.expire_locks(now);
			}
			state.flush_locks(key);
		}
		if tick.is_multiple_of(FILE_SCAN_TICKS) {
			let projects: Vec<String> = state.files.keys().cloned().collect();
			for project in projects {
				let changed = state.files.get_mut(&project).map(|i| i.scan().1).unwrap_or_default();
				if !changed.is_empty() {
					let msg = HostMsg::FilesChanged {
						project: project.clone(),
						paths: changed,
					};
					for s in state.conns.keys() {
						state.send(*s, msg.clone());
					}
				}
			}
		}
	}
}
