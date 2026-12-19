// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! Messages between Studio and a host: JSON, one per line over TCP, or passed directly in local mode.


use mochi_editor::{Actor, Lock, Op, Presence};
use serde::{Deserialize, Serialize};


/// A scene file of a hosted project.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SceneKey {
	pub project: String,
	/// Relative to the project, with `/` separators.
	pub path: String,
}


#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ClientMsg {
	/// Opens a scene (the project's start scene when `path` is `None`) and subscribes to its changes.
	OpenScene {
		req: u64,
		project: String,
		path: Option<String>,
	},
	CloseScene {
		scene: SceneKey,
	},
	/// The scene the user is looking at; MCP tools default to it.
	Focus {
		scene: SceneKey,
	},
	/// Ops already applied on the client.
	Edit {
		req: u64,
		scene: SceneKey,
		label: String,
		merge: Option<String>,
		ops: Vec<Op>,
	},
	Undo {
		req: u64,
		scene: SceneKey,
		redo: bool,
	},
	BeginStep {
		scene: SceneKey,
		label: String,
	},
	EndStep {
		scene: SceneKey,
	},
	CancelStep {
		scene: SceneKey,
	},
	Save {
		req: u64,
		scene: SceneKey,
	},
	Select {
		scene: SceneKey,
		entity: Option<String>,
	},
	ListFiles {
		req: u64,
		project: String,
	},
	ReadFile {
		req: u64,
		project: String,
		path: String,
	},
}


#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum HostMsg {
	/// First message of a connection.
	Welcome {
		actor: Actor,
		projects: Vec<String>,
	},
	Reply {
		req: u64,
		result: Result<Reply, String>,
	},
	/// An edit, undo or redo applied by the host. `origin` is the request id when it answers one of `actor`'s requests.
	Changed {
		scene: SceneKey,
		version: u64,
		actor: Actor,
		label: String,
		origin: Option<u64>,
		ops: Vec<Op>,
		dirty: bool,
	},
	Saved {
		scene: SceneKey,
		by: Actor,
	},
	Locks {
		scene: SceneKey,
		locks: Vec<Lock>,
	},
	Presence {
		scene: SceneKey,
		presence: Vec<Presence>,
	},
	/// Project files changed on the host.
	FilesChanged {
		project: String,
		paths: Vec<String>,
	},
	/// Something to show in the console.
	Notice {
		text: String,
	},
}


#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
	Done,
	Scene(Snapshot),
	Files(Vec<FileEntry>),
	/// Base64.
	File(String),
}


/// A scene as the host has it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
	pub scene: SceneKey,
	pub version: u64,
	pub text: String,
	pub dirty: bool,
	pub locks: Vec<Lock>,
	pub presence: Vec<Presence>,
}


#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
	pub path: String,
	pub size: u64,
	pub hash: String,
}


#[cfg(test)]
mod tests {
	use super::*;
	use mochi_editor::scene_doc::new_entity;
	use mochi_editor::{ActorKind, SessionId, Slot, UserId};
	use mochi_reflect::Value;

	#[test]
	fn ops_survive_the_wire() {
		let entity = new_entity("Lamp", mochi_math_vec(), Vec::new());
		let id = entity.id.unwrap();
		let ops = vec![
			Op::Insert {
				parent: None,
				index: Some(2),
				entity: entity.clone(),
			},
			Op::SetEntry {
				slot: Slot::Override { instance: id, target: 7 },
				component: "PointLight".into(),
				value: Some(mochi_reflect_value()),
				at: None,
			},
			Op::SetEntry {
				slot: Slot::Own(id),
				component: "Tag".into(),
				value: None,
				at: Some(1),
			},
			Op::Remove { id },
		];
		let msg = ClientMsg::Edit {
			req: 1,
			scene: SceneKey {
				project: "p".into(),
				path: "a.mscene.ron".into(),
			},
			label: "x".into(),
			merge: None,
			ops: ops.clone(),
		};
		let back: ClientMsg = serde_json::from_str(&serde_json::to_string(&msg).unwrap()).unwrap();
		let ClientMsg::Edit { ops: back_ops, .. } = back else { panic!() };
		assert_eq!(back_ops, ops);

		let actor = Actor::new(UserId::new("u"), ActorKind::Agent, SessionId(3), "claude");
		let reply = HostMsg::Welcome { actor, projects: vec![] };
		assert!(serde_json::to_string(&reply).unwrap().contains("\"t\":\"welcome\""));
	}

	fn mochi_math_vec() -> mochi_math::Vec3<f32> {
		mochi_math::Vec3::new(1.0, 2.5, -3.0)
	}

	fn mochi_reflect_value() -> Value {
		Value::Struct(vec![
			("intensity".into(), Value::Float(4.25)),
			("color".into(), Value::Vec3([1.0, 0.5, 0.25])),
		])
	}
}
