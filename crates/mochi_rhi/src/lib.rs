// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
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
