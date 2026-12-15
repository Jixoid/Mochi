// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::process::exit;
use owo_colors::OwoColorize;

pub mod compile;
pub mod debug;
pub mod export;
pub mod init;
pub mod pack;
mod progress;
pub mod run;
pub mod unpack;

macro_rules! exit_panic {
	($($arg:tt)+) => {
		$crate::exit_panic_impl(format_args!($($arg)+))
	};
}

pub(crate) use exit_panic;

pub(crate) fn exit_panic_impl(args: std::fmt::Arguments) -> ! {
	eprintln!("{}{} {}", "error".red().bold(), ":".bright_black(), args);
	exit(1);
}
