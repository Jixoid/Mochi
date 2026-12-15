// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use crate::{AsAny, AudioCallback, error::AhiResult};


pub trait Device: AsAny + Send + Sync {
	fn start(&mut self) -> bool;
	fn stop(&mut self);
	fn is_playing(&self) -> bool;

	fn set_callback(&mut self, callback: AudioCallback);

	fn sample_rate(&self) -> u32;
	fn channels(&self) -> u16;
}


pub trait DeviceBuilder: AsAny + Send + Sync {
	fn name(&self) -> &'static str;
	fn build(&self, app_name: &str, major: u16, minor: u16, patch: u16) -> AhiResult<Box<dyn Device>>;
}
