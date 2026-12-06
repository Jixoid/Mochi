/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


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
fn do_hook_registers_and_invokes_callbacks() {
	HOOK_CALLS.store(0, Ordering::SeqCst);
	PluginSystem::clear_hooks();
	PluginSystem::do_hook(HookThing::Update, sample_hook);
	PluginSystem::do_hook(HookThing::Update, sample_hook);

	PluginSystem::invoke_hooks(HookThing::Update);
	assert_eq!(HOOK_CALLS.load(Ordering::SeqCst), 2);

	PluginSystem::clear_hooks();
	HOOK_CALLS.store(0, Ordering::SeqCst);
	PluginSystem::invoke_hooks(HookThing::Update);
	assert_eq!(HOOK_CALLS.load(Ordering::SeqCst), 0);
}
