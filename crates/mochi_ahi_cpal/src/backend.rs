/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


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
