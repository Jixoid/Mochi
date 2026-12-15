// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use crate::RhiResult;
use crate::command::Command;


pub trait CommandManager: Send + Sync {
	fn allocate_graphics_command(&self) -> RhiResult<Box<dyn Command>>;

	fn submit(&self, cmd: &dyn Command);
	fn submit_sync(&self, cmd: &dyn Command);
}
