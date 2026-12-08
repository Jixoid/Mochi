// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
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
