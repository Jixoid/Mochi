// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use crate::{AsAny, RhiResult};


pub trait QueryPool: AsAny + Send + Sync {
	fn count(&self) -> u32;
	fn timestamp_period_ns(&self) -> f32;
	fn get_results(&self, first: u32, count: u32) -> RhiResult<Vec<u64>>;
	/// Non-blocking variant: `Ok(None)` while any query in the range is still pending
	fn try_get_results(&self, first: u32, count: u32) -> RhiResult<Option<Vec<u64>>>;
}
