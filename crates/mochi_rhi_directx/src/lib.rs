// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

#![cfg(target_os = "windows")]
// Not checked on Linux, so `cargo fix` cannot clean it up from here; revisit on Windows.
#![allow(unreachable_pub)]


mod command;
mod convert;
mod external;
mod manager;
mod object;
mod pipeline;

pub(crate) use command::*;
pub(crate) use convert::*;
pub(crate) use external::*;
pub(crate) use manager::*;
pub(crate) use object::*;
pub(crate) use pipeline::*;

pub use manager::DxDeviceBuilder;
