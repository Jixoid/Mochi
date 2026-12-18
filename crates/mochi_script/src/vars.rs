// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::collections::HashMap;


/// Per-entity key-value numeric variables (e.g., `"hp"`, `"damage"`, `"team"`)
/// accessible from scripts without coupling entities via global variables.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScriptVars {
	pub vars: HashMap<String, f32>,
}

impl ScriptVars {
	pub fn new() -> Self {
		Self { vars: HashMap::new() }
	}

	pub fn get(&self, key: &str) -> Option<f32> {
		self.vars.get(key).copied()
	}

	pub fn set(&mut self, key: impl Into<String>, value: f32) {
		self.vars.insert(key.into(), value);
	}
}
