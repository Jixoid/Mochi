// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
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
