// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use mochi_editor::scene_doc::new_entity;
use mochi_editor::{ActorKind, NodeSource, UserId};
use mochi_files::document::Document;
use mochi_math::Vec3;
use mochi_mcp::{Backend, McpClient};
use mochi_reflect::Value;
use serde_json::json;

use crate::mcp::McpSession;
use crate::{ClientMsg, ClientScene, Host, HostLink, HostMsg, ProjectEntry, Received, Reply, Role, UserConfig};


fn project(tag: &str) -> PathBuf {
	let dir = std::env::temp_dir().join(format!("mochi_server_{tag}_{}", std::process::id()));
	let _ = std::fs::remove_dir_all(&dir);
	std::fs::create_dir_all(dir.join("scenes")).unwrap();
	std::fs::write(
		dir.join("mochi.ron"),
		"ProjectConfig(name: \"T\", version: \"0.1.0\", window: WindowConfig(title: \"T\", width: 8, height: 8, vsync: true), \
		 scene: SceneConfig(start_scene: \"scenes/main.mscene.ron\"))",
	)
	.unwrap();
	let doc = Document {
		entities: vec![new_entity("A", Vec3::ZERO, Vec::new()), new_entity("B", Vec3::ZERO, Vec::new())],
	};
	std::fs::write(dir.join("scenes/main.mscene.ron"), doc.to_text()).unwrap();
	dir
}

fn user(id: &str, kind: ActorKind, role: Role) -> UserConfig {
	UserConfig {
		id: id.into(),
		name: id.to_uppercase(),
		kind,
		role,
		token: format!("{id}-token-0123456789"),
	}
}

fn host(dir: &Path) -> Arc<Host> {
	Host::new(
		vec![ProjectEntry {
			name: "t".into(),
			dir: dir.to_path_buf(),
		}],
		vec![
			user("ann", ActorKind::Human, Role::Editor),
			user("bob", ActorKind::Human, Role::Editor),
			user("vic", ActorKind::Human, Role::Viewer),
			user("bot", ActorKind::Agent, Role::Editor),
		],
	)
}

struct Client {
	link: HostLink,
	scene: ClientScene,
	events: Receiver<HostMsg>,
}

fn join(host: &Arc<Host>, dir: &Path, id: &str) -> Client {
	let (tx, events) = mpsc::channel();
	let link = HostLink::local(Arc::clone(host), &UserId::new(id), move |m| {
		let _ = tx.send(m);
	})
	.unwrap();
	let Reply::Scene(snapshot) = link
		.request(|req| ClientMsg::OpenScene {
			req,
			project: "t".into(),
			path: None,
		})
		.unwrap()
	else {
		panic!("not a scene")
	};
	let scene = ClientScene::new(dir, snapshot, link.actor().session).unwrap();
	Client { link, scene, events }
}

impl Client {
	/// Takes in what has arrived.
	fn sync(&mut self) -> Vec<Received> {
		let mut out = Vec::new();
		while let Ok(msg) = self.events.recv_timeout(Duration::from_millis(100)) {
			out.push(self.scene.receive(&msg));
		}
		out
	}

	fn rename(&mut self, index: usize, name: &str) -> Result<(), String> {
		self
			.scene
			.edit(&self.link, "Rename", None, |tx| {
				tx.set_node_component(&NodeSource::Own(vec![index]), "Name", Value::String(name.into()))
			})
			.map(|_| ())
	}

	fn name(&mut self, index: usize) -> String {
		match self.scene.doc_mut().node_component(&NodeSource::Own(vec![index]), "Name") {
			Some(Value::String(s)) => s,
			other => panic!("{other:?}"),
		}
	}
}


#[test]
fn clients_see_each_other_and_locks_keep_them_apart() {
	let dir = project("sync");
	let host = host(&dir);
	let mut ann = join(&host, &dir, "ann");
	let mut bob = join(&host, &dir, "bob");

	ann.rename(0, "Ann's").unwrap();
	ann.sync();
	assert!(bob.sync().iter().any(|r| matches!(r, Received::Changes(_))));
	assert_eq!(bob.name(0), "Ann's");
	assert!(bob.scene.dirty());

	let refused = bob.rename(0, "Bob's").unwrap_err();
	assert!(refused.contains("ANN"), "{refused}");
	assert_eq!(bob.name(0), "Ann's");
	bob.rename(1, "Bob's").unwrap();

	ann.sync();
	assert_eq!(ann.name(1), "Bob's");
	let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn edits_on_their_way_are_rebased_on_others() {
	let dir = project("rebase");
	let host = host(&dir);
	let mut ann = join(&host, &dir, "ann");
	let mut bob = join(&host, &dir, "bob");

	bob.rename(1, "Bob's").unwrap();
	ann.rename(0, "Ann's").unwrap();
	let got = ann.sync();
	assert!(!got.iter().any(|r| matches!(r, Received::Resync(_))), "{got:?}");
	assert_eq!((ann.name(0), ann.name(1)), ("Ann's".into(), "Bob's".into()));
	bob.sync();
	assert_eq!((bob.name(0), bob.name(1)), ("Ann's".into(), "Bob's".into()));

	ann.link.send(ClientMsg::Undo {
		req: ann.link.next_req(),
		scene: ann.scene.key().clone(),
		redo: false,
	});
	ann.sync();
	bob.sync();
	assert_eq!((ann.name(0), bob.name(0)), ("A".into(), "A".into()));
	assert_eq!(bob.name(1), "Bob's");
	let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn viewers_cannot_edit() {
	let dir = project("viewer");
	let host = host(&dir);
	let mut vic = join(&host, &dir, "vic");
	vic.rename(0, "Vic's").unwrap();
	assert!(vic.sync().iter().any(|r| matches!(r, Received::Resync(_))));
	let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn agents_edit_through_tools_and_people_see_it() {
	let dir = project("agent");
	let host = host(&dir);
	let mut ann = join(&host, &dir, "ann");
	host.handle(
		ann.link.actor().session,
		ClientMsg::Focus {
			scene: ann.scene.key().clone(),
		},
	);
	let bot = McpSession::start(Arc::clone(&host), host.user_by_token("bot-token-0123456789").unwrap());
	let client = McpClient {
		name: Some("claude-code".into()),
	};

	for tool in bot.tools() {
		let result = bot.call_tool(&client, tool.name, &json!({}));
		if let Err(e) = &result {
			assert!(!e.starts_with("Unknown tool"), "{}: {e}", tool.name);
		}
	}

	let listed = bot.call_tool(&client, "list_entities", &json!({})).unwrap().value;
	let a = listed["entities"][0]["ref"].as_str().unwrap().to_string();
	bot
		.call_tool(&client, "rename_entity", &json!({ "entity": a, "name": "Bot's" }))
		.unwrap();
	ann.sync();
	assert_eq!(ann.name(0), "Bot's");

	let held = ann.rename(0, "Mine").unwrap_err();
	assert!(held.contains("claude-code (agent)"), "{held}");

	let info = bot
		.call_tool(&client, "describe_component", &json!({ "component": "Name" }))
		.unwrap()
		.value;
	assert_eq!(info["component"], "Name");
	assert!(bot.call_tool(&client, "undo", &json!({})).is_ok());
	ann.sync();
	assert_eq!(ann.name(0), "A");

	let activity = bot.call_tool(&client, "read_activity", &json!({})).unwrap().value;
	assert!(
		activity["lines"]
			.as_array()
			.unwrap()
			.iter()
			.any(|l| l.as_str().unwrap().contains("claude-code (agent)"))
	);
	bot.closed();
	let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn studios_and_mcp_clients_share_one_port() {
	use std::io::{BufRead, BufReader, Write};

	let dir = project("tcp");
	let host = host(&dir);
	let listener = crate::Listener::start(Arc::clone(&host), "127.0.0.1:0", crate::Accept { studios: true, mcp: true }).unwrap();
	let addr = listener.addr().to_string();

	assert!(HostLink::connect(&addr, "wrong-token-0123456789", |_| {}).is_err());
	let (tx, events) = mpsc::channel();
	let link = HostLink::connect(&addr, "ann-token-0123456789", move |m| {
		let _ = tx.send(m);
	})
	.unwrap();
	assert!(link.is_remote());
	assert_eq!(link.projects(), ["t"]);
	let Reply::Scene(snapshot) = link
		.request(|req| ClientMsg::OpenScene {
			req,
			project: "t".into(),
			path: None,
		})
		.unwrap()
	else {
		panic!()
	};
	let mut ann = Client {
		scene: ClientScene::new(&dir, snapshot, link.actor().session).unwrap(),
		link,
		events,
	};
	ann.link.send(ClientMsg::Focus {
		scene: ann.scene.key().clone(),
	});

	let mut mcp = std::net::TcpStream::connect(&addr).unwrap();
	let mut lines = BufReader::new(mcp.try_clone().unwrap());
	writeln!(mcp, "{} bot-token-0123456789", mochi_mcp::HANDSHAKE).unwrap();
	let mut call = |body: serde_json::Value| {
		writeln!(mcp, "{body}").unwrap();
		let mut line = String::new();
		lines.read_line(&mut line).unwrap();
		serde_json::from_str::<serde_json::Value>(&line).unwrap()
	};
	call(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "clientInfo": { "name": "remote-bot" } } }));
	let listed = call(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "list_entities", "arguments": {} } }));
	let a = listed["result"]["structuredContent"]["entities"][1]["ref"]
		.as_str()
		.unwrap()
		.to_string();
	let renamed = call(json!({
		"jsonrpc": "2.0", "id": 3, "method": "tools/call",
		"params": { "name": "rename_entity", "arguments": { "entity": a, "name": "Remote" } }
	}));
	assert_eq!(renamed["result"]["isError"], false, "{renamed}");

	ann.sync();
	assert_eq!(ann.name(1), "Remote");
	ann.rename(0, "Ann's").unwrap();
	ann.sync();
	let read = call(json!({ "jsonrpc": "2.0", "id": 4, "method": "resources/read", "params": { "uri": "mochi://scene/current" } }));
	assert!(read.to_string().contains("Ann's"), "{read}");
	let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn agents_build_in_bulk_and_see_the_files() {
	let dir = project("bulk");
	let host = host(&dir);
	let bot = McpSession::start(Arc::clone(&host), host.user_by_token("bot-token-0123456789").unwrap());
	let client = McpClient::default();
	let call = |name: &str, args: serde_json::Value| bot.call_tool(&client, name, &args).map(|out| out.value);

	assert_eq!(call("list_scenes", json!({})).unwrap()["files"], json!(["scenes/main.mscene.ron"]));
	assert_eq!(call("list_assets", json!({})).unwrap()["files"].as_array().unwrap().len(), 2);
	assert!(call("list_assets", json!({ "dir": "nothing" })).is_err());

	let scene = "scenes/main.mscene.ron";
	let list = json!([
		{ "name": "Corridor", "position": [1.0, 2.0, 3.0] },
		{ "name": "Lamp", "parent": "Corridor", "rotation": [0.0, 90.0, 0.0], "scale": [2.0, 2.0, 2.0] },
	]);
	let made = call("create_entities", json!({ "scene": scene, "entities": list })).unwrap();
	assert_eq!(made["created"].as_array().unwrap().len(), 2);
	let lamp = call("get_entity", json!({ "scene": scene, "entity": "Corridor/Lamp" })).unwrap();
	let transform = lamp["components"]["Transform"].as_str().unwrap().to_string();
	assert!(transform.contains("0.7071") && transform.contains("2.0"), "{transform}");

	let broken = json!([{ "name": "Fine" }, { "name": "Bad", "parent": "Nobody" }]);
	assert!(call("create_entities", json!({ "scene": scene, "entities": broken })).unwrap_err().contains("entity 1"));
	assert!(call("get_entity", json!({ "scene": scene, "entity": "Fine" })).is_err());

	assert!(call("read_file", json!({ "path": "mochi.ron" })).unwrap().as_str().unwrap().contains("start_scene"));
	for refused in ["write_file", "compile", "run_game", "draw_image", "make_normal_map", "paint_tilemap"] {
		let args = json!({ "path": "a.qw", "content": "" });
		assert!(call(refused, args).unwrap_err().contains("server"), "{refused}");
	}
	let _ = std::fs::remove_dir_all(&dir);
}
