// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with QW. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use mochi_plugin::{Error, HookThing, PluginSystem};


fn assert_send_sync<T: Send + Sync>() {}


#[test]
fn plugin_system_is_send_and_sync() {
	assert_send_sync::<PluginSystem>();
}

#[test]
fn loading_missing_plugin_returns_file_not_found() {
	let mut sys = PluginSystem::new();
	let err = sys
		.load_plugin(Path::new("definitely_does_not_exist_mochi_plugin.so"))
		.unwrap_err();
	assert_eq!(err, Error::FileNotFound);
}

static HOOK_CALLS: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn sample_hook() {
	HOOK_CALLS.fetch_add(1, Ordering::SeqCst);
}

#[test]
fn do_hook_registers_invokes_and_cleans_up_per_plugin() {
	HOOK_CALLS.store(0, Ordering::SeqCst);
	PluginSystem::clear_hooks();
	PluginSystem::do_hook(1, HookThing::Update, sample_hook);
	PluginSystem::do_hook(2, HookThing::Update, sample_hook);

	PluginSystem::invoke_hooks(HookThing::Update);
	assert_eq!(HOOK_CALLS.load(Ordering::SeqCst), 2);

	// Unloading plugin 1 must remove only plugin 1's hook
	PluginSystem::remove_plugin_hooks(1);
	HOOK_CALLS.store(0, Ordering::SeqCst);
	PluginSystem::invoke_hooks(HookThing::Update);
	assert_eq!(HOOK_CALLS.load(Ordering::SeqCst), 1);

	PluginSystem::clear_hooks();
	HOOK_CALLS.store(0, Ordering::SeqCst);
	PluginSystem::invoke_hooks(HookThing::Update);
	assert_eq!(HOOK_CALLS.load(Ordering::SeqCst), 0);
}
