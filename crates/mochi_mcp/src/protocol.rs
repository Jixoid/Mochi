// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use serde_json::{Value, json};

use crate::{Backend, McpClient, ToolOutput, ToolResult};


/// Used when the client asks for none.
const PROTOCOL_VERSION: &str = "2025-06-18";

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;


#[derive(Default)]
pub(crate) struct Session {
	pub(crate) client: McpClient,
}


/// Answers one JSON-RPC message; `None` for notifications and responses.
pub(crate) fn handle_line(backend: &dyn Backend, session: &mut Session, line: &str) -> Option<String> {
	let message: Value = match serde_json::from_str(line) {
		Ok(m) => m,
		Err(e) => return Some(error(Value::Null, PARSE_ERROR, &format!("invalid JSON: {e}"))),
	};
	let Some(method) = message.get("method").and_then(Value::as_str) else {
		// A response to a request we never send, or garbage.
		return message
			.get("id")
			.is_none()
			.then(|| error(Value::Null, INVALID_REQUEST, "expected a JSON-RPC request object"));
	};
	let id = message.get("id").cloned()?;
	let params = message.get("params").cloned().unwrap_or(Value::Null);
	Some(match request(backend, session, method, &params) {
		Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string(),
		Err((code, msg)) => error(id, code, &msg),
	})
}

fn request(backend: &dyn Backend, session: &mut Session, method: &str, params: &Value) -> Result<Value, (i64, String)> {
	match method {
		"initialize" => {
			if let Some(name) = params.pointer("/clientInfo/name").and_then(Value::as_str) {
				session.client.name = Some(name.to_string());
			}
			let version = params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL_VERSION);
			let mut result = json!({
				"protocolVersion": version,
				"capabilities": { "tools": {}, "resources": {} },
				"serverInfo": { "name": "mochi", "version": env!("CARGO_PKG_VERSION") },
			});
			if let Some(instructions) = backend.instructions() {
				result["instructions"] = Value::String(instructions);
			}
			Ok(result)
		}
		"ping" | "logging/setLevel" => Ok(json!({})),
		"tools/list" => Ok(json!({ "tools": backend.tools().iter().map(|t| json!({
			"name": t.name,
			"description": t.description,
			"inputSchema": t.input_schema,
			"annotations": { "readOnlyHint": t.read_only },
		})).collect::<Vec<_>>() })),
		"tools/call" => {
			let name = params
				.get("name")
				.and_then(Value::as_str)
				.ok_or((INVALID_PARAMS, "missing tool name".to_string()))?;
			let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
			if !backend.tools().iter().any(|t| t.name == name) {
				return Err((INVALID_PARAMS, format!("unknown tool `{name}`")));
			}
			Ok(tool_result(backend.call_tool(&session.client, name, &args)))
		}
		"resources/list" => Ok(json!({ "resources": backend.resources().iter().map(|r| json!({
			"uri": r.uri,
			"name": r.name,
			"description": r.description,
			"mimeType": r.mime_type,
		})).collect::<Vec<_>>() })),
		"resources/templates/list" => Ok(json!({ "resourceTemplates": [] })),
		"resources/read" => {
			let uri = params
				.get("uri")
				.and_then(Value::as_str)
				.ok_or((INVALID_PARAMS, "missing uri".to_string()))?;
			let mime = backend
				.resources()
				.into_iter()
				.find(|r| r.uri == uri)
				.map_or("text/plain", |r| r.mime_type);
			let text = backend.read_resource(&session.client, uri).map_err(|e| (INVALID_PARAMS, e))?;
			Ok(json!({ "contents": [{ "uri": uri, "mimeType": mime, "text": text }] }))
		}
		"prompts/list" => Ok(json!({ "prompts": [] })),
		other => Err((METHOD_NOT_FOUND, format!("unknown method `{other}`"))),
	}
}

fn tool_result(result: ToolResult) -> Value {
	match result {
		Ok(ToolOutput { value, png }) => {
			let text = match &value {
				Value::String(text) => text.clone(),
				value => serde_json::to_string_pretty(value).unwrap_or_default(),
			};
			let mut content = vec![json!({ "type": "text", "text": text })];
			content.extend(png.map(|data| json!({ "type": "image", "data": data, "mimeType": "image/png" })));
			let mut out = json!({ "content": content, "isError": false });
			if value.is_object() {
				out["structuredContent"] = value;
			}
			out
		}
		Err(msg) => json!({ "content": [{ "type": "text", "text": msg }], "isError": true }),
	}
}

fn error(id: Value, code: i64, message: &str) -> String {
	json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }).to_string()
}


#[cfg(test)]
mod tests {
	use super::*;
	use crate::Tool;

	struct Echo;

	impl Backend for Echo {
		fn tools(&self) -> Vec<Tool> {
			vec![Tool {
				name: "echo",
				description: "Echoes its arguments",
				input_schema: json!({ "type": "object" }),
				read_only: true,
			}]
		}

		fn call_tool(&self, client: &McpClient, _name: &str, args: &Value) -> ToolResult {
			match args.get("fail") {
				Some(_) => Err("failed".into()),
				None => Ok(ToolOutput {
					value: json!({ "args": args, "client": client.name }),
					png: args.get("draw").map(|_| "AAAA".into()),
				}),
			}
		}

		fn read_resource(&self, _client: &McpClient, uri: &str) -> Result<String, String> {
			Err(format!("no resource {uri}"))
		}
	}

	fn session() -> Session {
		Session::default()
	}

	fn call(session: &mut Session, line: &str) -> Value {
		serde_json::from_str(&handle_line(&Echo, session, line).expect("a response")).unwrap()
	}

	#[test]
	fn initialize_echoes_version_and_records_client() {
		let mut s = session();
		let r = call(
			&mut s,
			r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","clientInfo":{"name":"claude"}}}"#,
		);
		assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
		assert_eq!(s.client.name.as_deref(), Some("claude"));
		assert!(handle_line(&Echo, &mut s, r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
	}

	#[test]
	fn tool_calls_return_content_and_errors() {
		let mut s = session();
		let ok = call(
			&mut s,
			r#"{"jsonrpc":"2.0","id":"a","method":"tools/call","params":{"name":"echo","arguments":{"x":1}}}"#,
		);
		assert_eq!(ok["id"], "a");
		assert_eq!(ok["result"]["isError"], false);
		assert_eq!(ok["result"]["structuredContent"]["args"]["x"], 1);

		assert_eq!(ok["result"]["content"].as_array().unwrap().len(), 1);

		let drawn = call(
			&mut s,
			r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"echo","arguments":{"draw":true}}}"#,
		);
		assert_eq!(drawn["result"]["content"][1]["mimeType"], "image/png");

		let failed = call(
			&mut s,
			r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"echo","arguments":{"fail":true}}}"#,
		);
		assert_eq!(failed["result"]["isError"], true);

		let unknown = call(&mut s, r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"nope"}}"#);
		assert_eq!(unknown["error"]["code"], INVALID_PARAMS);

		let missing = call(&mut s, r#"{"jsonrpc":"2.0","id":4,"method":"nope"}"#);
		assert_eq!(missing["error"]["code"], METHOD_NOT_FOUND);

		let garbage = call(&mut s, "{not json");
		assert_eq!(garbage["error"]["code"], PARSE_ERROR);
	}
}
