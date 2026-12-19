// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::fmt;

use serde::{Deserialize, Serialize};


/// Who a user is, the same across sessions and machines: their undo history and locks follow it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UserId(String);

impl UserId {
	pub fn new(id: impl Into<String>) -> Self {
		Self(id.into())
	}

	pub fn as_str(&self) -> &str {
		&self.0
	}
}

impl fmt::Display for UserId {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str(&self.0)
	}
}


/// One connection to a host (a Studio window or an MCP client), unique within the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SessionId(pub u64);


#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ActorKind {
	/// A person in Studio.
	Human,
	/// A program, such as an AI agent over MCP.
	Agent,
}


/// Who makes an edit. People and agents follow the same rules; the kind is shown to others.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actor {
	pub user: UserId,
	pub kind: ActorKind,
	pub session: SessionId,
	/// Shown to others: the user's name, or the agent's client name.
	pub name: String,
}

impl Actor {
	pub fn new(user: UserId, kind: ActorKind, session: SessionId, name: impl Into<String>) -> Self {
		Self {
			user,
			kind,
			session,
			name: name.into(),
		}
	}

	/// A short name for messages: `Kadir`, `claude (agent)`.
	pub fn label(&self) -> String {
		match self.kind {
			ActorKind::Human => self.name.clone(),
			ActorKind::Agent => format!("{} (agent)", self.name),
		}
	}
}
