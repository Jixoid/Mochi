// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! The session host: projects, open scenes, connected people and agents, edits and locks. Studio is always its client:
//! in the same process in local mode, over TCP (`mochi-server`) in remote mode. MCP clients are served by the host too.


mod client;
mod config;
mod files;
mod host;
mod link;
mod mcp;
mod net;
mod paint;
mod programs;
mod saved;
#[cfg(test)]
mod tests;
mod tools;
mod wire;


pub use client::{ClientScene, Received};
pub use config::{ProjectEntry, Role, ServerConfig, UserConfig, client_token, server_config_file};
pub use files::{base64_decode, checked_rel, hash};
pub use host::Host;
pub use link::{HostLink, STUDIO_HANDSHAKE};
pub use net::{Accept, Listener};
pub use saved::{SavedServer, SavedServers};
pub use wire::{ClientMsg, FileEntry, HostMsg, Reply, SceneKey, Snapshot};
