// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! Studio's connection to the session host that owns the scenes: one in this process (local mode, which can also serve
//! MCP clients) or a `mochi-server` (remote mode, with the project's files mirrored into the user cache folder).
//! What the host sends waits in an inbox until the UI thread takes it.


use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use mochi_editor::{ActorKind, UserId};
use mochi_files::document::Document;
use mochi_mcp::{Announcement, ConnectionInfo};
use mochi_server::{
	Accept, ClientMsg, ClientScene, FileEntry, Host, HostLink, HostMsg, Listener, ProjectEntry, Reply, Role, SceneKey, Snapshot, UserConfig,
};


const LOCAL_USER: &str = "local";

/// The connection `mochi-studio --server` made before the editor opened.
static REMOTE: Mutex<Option<HostSession>> = Mutex::new(None);

pub fn set_remote(session: HostSession) {
	*REMOTE.lock().unwrap_or_else(|e| e.into_inner()) = Some(session);
}

pub fn take_remote() -> Option<HostSession> {
	REMOTE.lock().unwrap_or_else(|e| e.into_inner()).take()
}
const AGENT_USER: &str = "agent";


type Drain = Box<dyn Fn() + Send + Sync>;

/// Host messages for the UI thread; `wake` schedules a drain once the editor is up.
#[derive(Default)]
pub struct Inbox {
	queue: Mutex<Vec<HostMsg>>,
	scheduled: AtomicBool,
	wake: OnceLock<Drain>,
}

impl Inbox {
	fn push(&self, msg: HostMsg) {
		self.queue.lock().unwrap_or_else(|e| e.into_inner()).push(msg);
		self.poke();
	}

	fn poke(&self) {
		if let Some(wake) = self.wake.get()
			&& !self.scheduled.swap(true, Ordering::SeqCst)
		{
			wake();
		}
	}

	pub fn take(&self) -> Vec<HostMsg> {
		self.scheduled.store(false, Ordering::SeqCst);
		std::mem::take(&mut *self.queue.lock().unwrap_or_else(|e| e.into_inner()))
	}

	pub fn set_wake(&self, wake: Drain) {
		let _ = self.wake.set(wake);
		self.poke();
	}
}


struct Local {
	host: Arc<Host>,
	agent_token: String,
	mcp: Option<(Listener, Announcement)>,
}


pub struct HostSession {
	link: Arc<HostLink>,
	project: String,
	project_dir: PathBuf,
	local: Option<Local>,
	inbox: Arc<Inbox>,
	/// The entity reference last sent as this user's selection.
	pub(crate) shown_selection: Option<(SceneKey, Option<String>)>,
}

impl HostSession {
	/// A host in this process for the project at `project_dir`.
	pub fn local(project_dir: &Path) -> Result<Self, String> {
		let me = std::env::var("USER")
			.or_else(|_| std::env::var("USERNAME"))
			.unwrap_or_else(|_| "You".into());
		let user = |id: &str, name: String, kind| UserConfig {
			id: id.into(),
			name,
			kind,
			role: Role::Editor,
			token: mochi_mcp::new_token(),
		};
		let agent = user(AGENT_USER, "Agent".into(), ActorKind::Agent);
		let agent_token = agent.token.clone();
		let project = project_dir
			.file_name()
			.map_or("project".into(), |n| n.to_string_lossy().into_owned());
		let host = Host::local(
			ProjectEntry {
				name: project.clone(),
				dir: project_dir.to_path_buf(),
			},
			vec![user(LOCAL_USER, me, ActorKind::Human), agent],
		);
		let inbox = Arc::new(Inbox::default());
		let sink = Arc::clone(&inbox);
		let link = Arc::new(HostLink::local(Arc::clone(&host), &UserId::new(LOCAL_USER), move |m| sink.push(m))?);
		Ok(Self {
			link,
			project,
			project_dir: project_dir.to_path_buf(),
			local: Some(Local {
				host,
				agent_token,
				mcp: None,
			}),
			inbox,
			shown_selection: None,
		})
	}

	/// Logs in to a `mochi-server` and mirrors `project` (the only one when `None`) into the user cache folder.
	pub fn remote(addr: &str, project: Option<&str>, progress: &dyn Fn(&str)) -> Result<Self, String> {
		let token = mochi_server::client_token(addr)?;
		let inbox = Arc::new(Inbox::default());
		let sink = Arc::clone(&inbox);
		progress(&format!("Connecting to {addr}"));
		let link = Arc::new(HostLink::connect(addr, &token, move |m| sink.push(m))?);
		let asked = project;
		let project = match project {
			Some(p) if link.projects().iter().any(|n| n == p) => p.to_string(),
			Some(p) => return Err(format!("{addr} has no project `{p}`; it has {}", link.projects().join(", "))),
			None => match link.projects() {
				[only] => only.clone(),
				all => return Err(format!("Name the project with --project: {addr} has {}", all.join(", "))),
			},
		};
		let mut saved = mochi_server::SavedServers::load();
		saved.remember(addr, asked, &token);
		if let Err(e) = saved.save() {
			mochi::except::mochi_warn!("Could not save {addr} to the server list: {e}");
		}
		let cache = mochi::project::UserDirs::for_app("Mochi").ok_or("no user cache folder on this platform")?;
		let safe_addr: String = addr
			.chars()
			.map(|c| if c.is_ascii_alphanumeric() || c == '.' { c } else { '_' })
			.collect();
		let project_dir = cache.cache().join("remote").join(safe_addr).join(&project);
		progress(&format!("Copying {project} from {addr}"));
		sync_mirror(&link, &project, &project_dir)?;
		Ok(Self {
			link,
			project,
			project_dir,
			local: None,
			inbox,
			shown_selection: None,
		})
	}

	pub fn link(&self) -> &HostLink {
		&self.link
	}

	pub fn inbox(&self) -> &Arc<Inbox> {
		&self.inbox
	}

	pub fn is_remote(&self) -> bool {
		self.local.is_none()
	}

	/// Where the project's files are: the project itself, or the mirror of a remote one.
	pub fn project_dir(&self) -> &Path {
		&self.project_dir
	}

	/// Refuses what would write project files, which belong to the server in remote mode.
	pub fn local_files(&self) -> Result<(), String> {
		match self.is_remote() {
			true => Err("Not available while connected to a server: the project's files are on the server".into()),
			false => Ok(()),
		}
	}

	/// Opens a scene or prefab (relative to the project) on the host.
	pub fn open_scene(&self, path: &str) -> Result<ClientScene, String> {
		let reply = self.link.request(|req| ClientMsg::OpenScene {
			req,
			project: self.project.clone(),
			path: Some(path.to_string()),
		})?;
		let Reply::Scene(snapshot) = reply else {
			return Err("The host sent something else than the scene".into());
		};
		let scene = ClientScene::new(&self.project_dir, snapshot, self.link.actor().session)?;
		self.focus(scene.key());
		Ok(scene)
	}

	/// An empty scene that no file and no host knows, for an editor without an open one.
	pub fn no_scene(&self) -> Result<ClientScene, String> {
		let snapshot = Snapshot {
			scene: SceneKey { project: self.project.clone(), path: String::new() },
			version: 0,
			text: Document::default().to_text(),
			dirty: false,
			locks: Vec::new(),
			presence: Vec::new(),
		};
		ClientScene::new(&self.project_dir, snapshot, self.link.actor().session)
	}

	pub fn focus(&self, scene: &SceneKey) {
		self.link.send(ClientMsg::Focus { scene: scene.clone() });
	}

	pub fn close_scene(&self, scene: &SceneKey) {
		self.link.send(ClientMsg::CloseScene { scene: scene.clone() });
	}

	pub fn save(&self, scene: &SceneKey) -> Result<(), String> {
		self.link.request(|req| ClientMsg::Save { req, scene: scene.clone() }).map(|_| ())
	}

	pub fn undo(&self, scene: &SceneKey, redo: bool) {
		self.link.send(ClientMsg::Undo {
			req: self.link.next_req(),
			scene: scene.clone(),
			redo,
		});
	}

	/// Shows the others what this user has selected, when it changed.
	pub fn show_selection(&mut self, scene: &SceneKey, entity: Option<String>) {
		if scene.path.is_empty() {
			return;
		}
		let shown = Some((scene.clone(), entity.clone()));
		if self.shown_selection != shown {
			self.shown_selection = shown;
			self.link.send(ClientMsg::Select {
				scene: scene.clone(),
				entity,
			});
		}
	}

	/// Lets MCP clients in through `mochi mcp` (local mode only). Returns the port.
	pub fn serve_mcp(&mut self) -> Result<u16, String> {
		let local = self
			.local
			.as_mut()
			.ok_or("Studio serves MCP only on its own projects; connect MCP clients to the server instead")?;
		let listener = Listener::start(Arc::clone(&local.host), "127.0.0.1:0", Accept { studios: false, mcp: true })?;
		let port = listener.addr().port();
		let info = ConnectionInfo {
			pid: std::process::id(),
			port,
			token: local.agent_token.clone(),
			project_dir: self.project_dir.clone(),
			started_unix: std::time::SystemTime::now()
				.duration_since(std::time::UNIX_EPOCH)
				.map_or(0, |d| d.as_secs()),
		};
		let dir = mochi_mcp::discovery_dir().ok_or("no user state folder on this platform")?;
		let announcement = info.announce(&dir)?;
		local.mcp = Some((listener, announcement));
		Ok(port)
	}

	/// Brings the mirror up to date in the background (remote mode).
	pub fn refresh_mirror(&self) {
		let (link, project, dir) = (Arc::clone(&self.link), self.project.clone(), self.project_dir.clone());
		let _ = std::thread::Builder::new().name("mochi-mirror".into()).spawn(move || {
			if let Err(e) = sync_mirror(&link, &project, &dir) {
				mochi::except::mochi_warn!("Updating the project copy: {e}");
			}
		});
	}
}


fn read_remote(link: &HostLink, project: &str, path: &str) -> Result<Vec<u8>, String> {
	match link.request(|req| ClientMsg::ReadFile {
		req,
		project: project.to_string(),
		path: path.to_string(),
	})? {
		Reply::File(data) => mochi_server::base64_decode(&data),
		_ => Err(format!("{path}: the server sent something else")),
	}
}

fn sync_mirror(link: &HostLink, project: &str, dir: &Path) -> Result<(), String> {
	let Reply::Files(files) = link.request(|req| ClientMsg::ListFiles {
		req,
		project: project.to_string(),
	})?
	else {
		return Err("The server did not list the project's files".into());
	};
	apply_listing(dir, &files, &|path| read_remote(link, project, path))
}

/// Makes `dir` hold exactly the listed files, fetching those that differ.
fn apply_listing(dir: &Path, files: &[FileEntry], fetch: &dyn Fn(&str) -> Result<Vec<u8>, String>) -> Result<(), String> {
	for file in files {
		let rel = mochi_server::checked_rel(&file.path)?;
		let path = dir.join(rel);
		if std::fs::read(&path).is_ok_and(|b| mochi_server::hash(&b) == file.hash) {
			continue;
		}
		let bytes = fetch(rel)?;
		if let Some(parent) = path.parent() {
			std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
		}
		std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
	}
	let listed: std::collections::HashSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
	let mut stack = vec![dir.to_path_buf()];
	while let Some(folder) = stack.pop() {
		let Ok(entries) = std::fs::read_dir(&folder) else { continue };
		for entry in entries.flatten() {
			let path = entry.path();
			let rel = path.strip_prefix(dir).unwrap_or(&path).to_string_lossy().replace('\\', "/");
			if rel == "target" || entry.file_name().to_string_lossy().starts_with('.') {
				continue;
			}
			if path.is_dir() {
				stack.push(path);
			} else if !listed.contains(rel.as_str()) {
				let _ = std::fs::remove_file(&path);
			}
		}
	}
	Ok(())
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_mirror_follows_the_listing() {
		let dir = std::env::temp_dir().join(format!("mochi_studio_mirror_{}", std::process::id()));
		let _ = std::fs::remove_dir_all(&dir);
		std::fs::create_dir_all(dir.join("old")).unwrap();
		std::fs::write(dir.join("old/gone.txt"), "x").unwrap();
		std::fs::write(dir.join("same.txt"), "same").unwrap();
		let files = vec![
			FileEntry {
				path: "same.txt".into(),
				size: 4,
				hash: mochi_server::hash(b"same"),
			},
			FileEntry {
				path: "new/file.txt".into(),
				size: 3,
				hash: mochi_server::hash(b"new"),
			},
		];
		let fetched = Mutex::new(Vec::new());
		apply_listing(&dir, &files, &|p| {
			fetched.lock().unwrap().push(p.to_string());
			Ok(b"new".to_vec())
		})
		.unwrap();
		assert_eq!(*fetched.lock().unwrap(), ["new/file.txt"]);
		assert!(!dir.join("old/gone.txt").exists());
		assert_eq!(std::fs::read_to_string(dir.join("new/file.txt")).unwrap(), "new");
		let _ = std::fs::remove_dir_all(&dir);
	}
}
