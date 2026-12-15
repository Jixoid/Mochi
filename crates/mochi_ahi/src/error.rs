// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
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
