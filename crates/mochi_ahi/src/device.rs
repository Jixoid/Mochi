/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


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
