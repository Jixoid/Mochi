// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use mochi_editor::{ActorKind, SessionId};
use mochi_mcp::{Backend, McpClient, Resource, Tool, ToolResult};
use serde_json::Value;

use crate::Host;
use crate::config::UserConfig;
use crate::tools;


const INSTRUCTIONS: &str = "Mochi scene editing, live and shared: people in Mochi Studio and other agents may edit the \
same scene. Tools work on the scene you opened last (open_scene), else the one a person looks at; most take an optional \
`scene` path. Entities are named by references from list_entities. Component values are text in Mochi's RON subset: \
`(field: 1.0, color: (1.0, 0.5, 0.2))`, `Variant`, `[a, b]`, `\"text\"`, `Entity(id)`; describe_component shows a \
component's fields. create_entities builds many at once. compile gives script and shader errors, run_game a picture \
and the log. A component someone else is editing is locked for a few seconds: retry later. Edits stay in memory \
until save_scene. undo/redo work on your own edits only.";

const SCENE_URI: &str = "mochi://scene/current";


/// One MCP connection: a host session for its user.
pub(crate) struct McpSession {
	host: Arc<Host>,
	session: SessionId,
	agent: bool,
	named: AtomicBool,
}

impl McpSession {
	pub(crate) fn start(host: Arc<Host>, user: &UserConfig) -> Self {
		let session = host.connect(user, None).session;
		Self {
			host,
			session,
			agent: user.kind == ActorKind::Agent,
			named: AtomicBool::new(false),
		}
	}

	fn name_once(&self, client: &McpClient) {
		if self.agent
			&& let Some(name) = &client.name
			&& !self.named.swap(true, Ordering::Relaxed)
		{
			self.host.rename(self.session, name);
		}
	}
}

impl Backend for McpSession {
	fn instructions(&self) -> Option<String> {
		Some(INSTRUCTIONS.to_string())
	}

	fn tools(&self) -> Vec<Tool> {
		tools::tools()
	}

	fn call_tool(&self, client: &McpClient, name: &str, args: &Value) -> ToolResult {
		self.name_once(client);
		tools::call(&self.host, self.session, name, args)
	}

	fn resources(&self) -> Vec<Resource> {
		vec![Resource {
			uri: SCENE_URI.into(),
			name: "Current scene".into(),
			description: "The scene the tools work on, as text, with unsaved edits".into(),
			mime_type: "text/plain",
		}]
	}

	fn read_resource(&self, client: &McpClient, uri: &str) -> Result<String, String> {
		self.name_once(client);
		match uri {
			SCENE_URI => {
				let key = self.host.resolve(self.session, None, None)?;
				self.host.read(&key, |s| s.doc().to_text())
			}
			other => Err(format!("No resource `{other}`")),
		}
	}

	fn closed(&self) {
		self.host.disconnect(self.session);
	}
}
