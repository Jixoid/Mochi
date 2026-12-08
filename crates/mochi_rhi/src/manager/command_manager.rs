// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use crate::RhiResult;
use crate::command::Command;


pub trait CommandManager: Send + Sync {
	fn allocate_graphics_command(&self) -> RhiResult<Box<dyn Command>>;

	fn submit(&self, cmd: &dyn Command);
	fn submit_sync(&self, cmd: &dyn Command);
}
