// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use serde_json::Value;


#[derive(Clone, Debug)]
pub struct Tool {
	pub name: &'static str,
	pub description: &'static str,
	/// JSON Schema of the arguments object.
	pub input_schema: Value,
	/// Whether the tool only reads (the `readOnlyHint` annotation).
	pub read_only: bool,
}

#[derive(Clone, Debug)]
pub struct Resource {
	pub uri: String,
	pub name: String,
	pub description: String,
	pub mime_type: &'static str,
}

/// What a tool gives back: JSON, and a picture for tools that make one.
#[derive(Clone, Debug)]
pub struct ToolOutput {
	pub value: Value,
	/// A PNG file as base64.
	pub png: Option<String>,
}

impl From<Value> for ToolOutput {
	fn from(value: Value) -> Self {
		Self { value, png: None }
	}
}

/// A tool's output, or an error message shown to the model.
pub type ToolResult = Result<ToolOutput, String>;


/// The connected client, as it introduced itself in `initialize`.
#[derive(Clone, Debug, Default)]
pub struct McpClient {
	pub name: Option<String>,
}


/// What the server exposes to one connection. Calls arrive on the connection's thread.
pub trait Backend: Send + Sync + 'static {
	/// Told to clients in `initialize`.
	fn instructions(&self) -> Option<String> {
		None
	}

	fn tools(&self) -> Vec<Tool>;

	fn call_tool(&self, client: &McpClient, name: &str, args: &Value) -> ToolResult;

	fn resources(&self) -> Vec<Resource> {
		Vec::new()
	}

	/// The resource's text.
	fn read_resource(&self, client: &McpClient, uri: &str) -> Result<String, String>;

	/// The client disconnected.
	fn closed(&self) {}
}
