// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use crate::Component;


/// Display name; scripts can look entities up by it.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[component(category = "General")]
pub struct Name(pub String);

impl Name {
	pub fn new(name: impl Into<String>) -> Self {
		Self(name.into())
	}

	pub fn as_str(&self) -> &str {
		&self.0
	}
}

/// Free-form group label (`"enemy"`, `"pickup"`) for script queries.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[component(category = "General")]
pub struct Tag(pub String);

impl Tag {
	pub fn new(tag: impl Into<String>) -> Self {
		Self(tag.into())
	}

	pub fn as_str(&self) -> &str {
		&self.0
	}
}
