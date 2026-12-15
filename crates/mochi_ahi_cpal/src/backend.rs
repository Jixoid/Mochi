// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_ahi::{AhiResult, Device, DeviceBuilder};

use crate::device::CpalDevice;


pub struct CpalDeviceBuilder {}

impl DeviceBuilder for CpalDeviceBuilder {
	fn name(&self) -> &'static str {
		"cpal"
	}

	fn build(&self, app_name: &str, major: u16, minor: u16, patch: u16) -> AhiResult<Box<dyn Device>> {
		CpalDevice::new(app_name, major, minor, patch).map(|d| Box::new(d) as Box<dyn Device>)
	}
}
