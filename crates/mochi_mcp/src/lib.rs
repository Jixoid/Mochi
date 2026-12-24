// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! A small Model Context Protocol server: JSON-RPC 2.0, one message per line, after a `MOCHI-MCP/1 <token>` handshake.
//! The tools come from a [`Backend`]; `mochi mcp` bridges a client's stdio to it.


mod backend;
mod bridge;
mod discovery;
mod protocol;
mod serve;


pub use backend::{Backend, McpClient, Resource, Tool, ToolOutput, ToolResult};
pub use bridge::{BridgeTarget, run_stdio_bridge};
pub use discovery::{Announcement, ConnectionInfo, discovery_dir, find_studio};
pub use serve::{HANDSHAKE, new_token, same_token, serve};
