// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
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
