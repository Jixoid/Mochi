/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use crate::{AsAny, RhiResult};


pub trait QueryPool: AsAny + Send + Sync {
	fn count(&self) -> u32;
	fn timestamp_period_ns(&self) -> f32;
	fn get_results(&self, first: u32, count: u32) -> RhiResult<Vec<u64>>;
}
