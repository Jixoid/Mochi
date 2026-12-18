// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


pub mod bus;
pub mod clip;
pub mod command;
mod components;
pub mod effects;
pub mod mixer;
pub mod stream;
pub mod system;
pub mod voice;

pub use bus::*;
pub use clip::*;
pub use command::*;
pub use components::{AudioListener, AudioRequest, AudioSource};
pub use effects::*;
pub use mixer::*;
pub use stream::*;
pub use system::*;
pub use voice::*;


/// Registers the components defined in this crate.
pub fn register(registry: &mut mochi_ecs::ComponentRegistry) {
	registry.register::<AudioSource>();
	registry.register::<AudioListener>();
}
