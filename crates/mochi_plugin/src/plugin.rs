// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use core::ffi;
use bitflags::bitflags;


pub const MOCHI_PLUGIN_VER: u64 = 0x1;

#[repr(u64)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum HookThing {
	Update,
}

bitflags! {
	#[derive(Copy, Clone)]
	pub struct Ability: u64 {}
}


#[repr(C)]
pub struct PluginContext {
	pub plg_id: u32,
	pub hook: unsafe extern "C" fn(plg_id: u32, thing: HookThing, hook: unsafe extern "C" fn()),
}

pub const MOCHI_PLUGIN_GET: &str = "MochiPluginGet";
pub type MochiPluginGet = unsafe extern "C" fn() -> *const MochiPlugin;


#[repr(C)]
#[derive(Copy, Clone)]
pub struct MochiPlugin {
	pub version: u64,
	pub name: *const ffi::c_char,
	pub ability: Ability,

	pub on_load: unsafe extern "C" fn(pctx: &PluginContext),
	pub on_unload: unsafe extern "C" fn(pctx: &PluginContext),
}

// SAFETY: `MochiPlugin` holds immutable static metadata (`name` C-string and function pointers)
// that remain valid for the lifetime of the loaded `Arc<Library>`.
unsafe impl Send for MochiPlugin {}
unsafe impl Sync for MochiPlugin {}
