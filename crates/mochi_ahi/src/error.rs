// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::fmt;


#[derive(Debug, Clone)]
pub enum AhiError {
	DeviceInitializationFailed(String),
	DeviceNotAvailable(String),
	StreamError(String),
	UnsupportedFormat(String),
}

impl fmt::Display for AhiError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::DeviceInitializationFailed(msg) => write!(f, "Audio device initialization failed: {msg}"),
			Self::DeviceNotAvailable(msg) => write!(f, "Audio device not available: {msg}"),
			Self::StreamError(msg) => write!(f, "Audio stream error: {msg}"),
			Self::UnsupportedFormat(msg) => write!(f, "Unsupported audio format: {msg}"),
		}
	}
}

impl std::error::Error for AhiError {}

pub type AhiResult<T> = Result<T, AhiError>;
