// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


pub mod command;
pub mod context;
pub mod error;
pub mod external;
pub mod format;
pub mod manager;
pub mod object;
pub mod pipeline;
pub mod types;


pub use object::*;
pub use pipeline::*;
pub use command::*;
pub use context::*;
pub use error::*;
pub use external::*;
pub use format::*;
pub use manager::*;
pub use types::*;


/// Blocking `submit_sync` calls since start; the frame profiler logs the per-second delta.
pub static SYNC_SUBMITS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub use bytemuck::NoUninit;
