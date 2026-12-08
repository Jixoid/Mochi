// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use libloading::{Library, Symbol};
pub use plugin::*;

mod plugin;


#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Error {
	FileNotFound,
	UnknownError,
	CouldNotLoaded,
	CorruptPlugin,
	PluginCrashed,
	IncompatiblePlugin,
	PluginNotFound,
	DuplicatePluginId,
}

static HOOK_REGISTRY: Mutex<Vec<(u32, HookThing, usize)>> = Mutex::new(Vec::new());

pub struct PluginSystem {
	libraries: HashMap<String, Arc<Library>>,
	plugins: HashMap<u32, (MochiPlugin, Arc<Library>)>,
	idx: u32,
}


impl PluginSystem {
	pub fn new() -> Self {
		Self {
			libraries: HashMap::default(),
			plugins: HashMap::default(),
			idx: 0,
		}
	}

	pub extern "C" fn do_hook(plg_id: u32, thing: HookThing, hook: unsafe extern "C" fn()) {
		if let Ok(mut hooks) = HOOK_REGISTRY.lock() {
			hooks.push((plg_id, thing, hook as usize));
		}
	}

	pub fn remove_plugin_hooks(plg_id: u32) {
		if let Ok(mut hooks) = HOOK_REGISTRY.lock() {
			hooks.retain(|(id, _, _)| *id != plg_id);
		}
	}

	pub fn invoke_hooks(thing: HookThing) {
		let fns: Vec<unsafe extern "C" fn()> = match HOOK_REGISTRY.lock() {
			Ok(hooks) => hooks
				.iter()
				.filter(|(_, t, _)| *t == thing)
				.map(|(_, _, ptr)| unsafe { std::mem::transmute::<usize, unsafe extern "C" fn()>(*ptr) })
				.collect(),
			Err(_) => Vec::new(),
		};
		for f in fns {
			unsafe {
				f();
			}
		}
	}

	pub fn clear_hooks() {
		if let Ok(mut hooks) = HOOK_REGISTRY.lock() {
			hooks.clear();
		}
	}

	pub fn plugin_count(&self) -> usize {
		self.plugins.len()
	}

	pub fn load_plugin(&mut self, path: &Path) -> Result<u32, Error> {
		if !path.exists() {
			return Err(Error::FileNotFound);
		}

		let path = path
			.canonicalize()
			.map_err(|_| Error::UnknownError)?
			.into_os_string()
			.into_string()
			.map_err(|_| Error::UnknownError)?;

		let worker = |lib: &Arc<Library>, idx: &mut u32, plugins: &mut HashMap<u32, (MochiPlugin, Arc<Library>)>| -> Result<u32, Error> {
			let getter: Symbol<MochiPluginGet> = unsafe { lib.get(MOCHI_PLUGIN_GET.as_bytes()) }.map_err(|_| Error::CorruptPlugin)?;
			let manifest = unsafe { getter() };

			let manifest = if !manifest.is_null() && manifest.is_aligned() {
				unsafe { *manifest }
			} else {
				return Err(Error::PluginCrashed);
			};

			if manifest.version != MOCHI_PLUGIN_VER {
				return Err(Error::IncompatiblePlugin);
			}

			*idx = idx.checked_add(1).ok_or(Error::DuplicatePluginId)?;
			let plg_id = *idx;

			if plugins.contains_key(&plg_id) {
				return Err(Error::DuplicatePluginId);
			}

			let pctx = PluginContext {
				plg_id,
				hook: Self::do_hook,
			};

			unsafe {
				(manifest.on_load)(&pctx);
			}

			plugins.insert(plg_id, (manifest, Arc::clone(lib)));
			Ok(plg_id)
		};

		use std::collections::hash_map::Entry::*;
		match self.libraries.entry(path.clone()) {
			Occupied(entry) => worker(entry.get(), &mut self.idx, &mut self.plugins),
			Vacant(entry) => {
				let lib = unsafe { Library::new(&path) }.map_err(|_| Error::CouldNotLoaded)?;
				let arc_lib = Arc::new(lib);
				let res = worker(&arc_lib, &mut self.idx, &mut self.plugins);
				if res.is_ok() {
					entry.insert(arc_lib);
				}
				res
			}
		}
	}

	pub fn unload_plugin(&mut self, id: u32) -> Result<(), Error> {
		match self.plugins.remove_entry(&id) {
			None => Err(Error::PluginNotFound),
			Some((idx, (plg, lib))) => {
				let pctx = PluginContext {
					plg_id: idx,
					hook: Self::do_hook,
				};

				unsafe { (plg.on_unload)(&pctx) }

				// Remove all hooks owned by this plugin before the shared library can be unloaded
				// to prevent dangling function pointers / use-after-free on subsequent invoke_hooks().
				Self::remove_plugin_hooks(idx);

				if Arc::strong_count(&lib) <= 2 {
					let fkey = self
						.libraries
						.iter()
						.find_map(|(key, it)| Arc::ptr_eq(&lib, it).then_some(key))
						.cloned();

					if let Some(fkey) = fkey {
						self.libraries.remove(&fkey);
					}
				}

				Ok(())
			}
		}
	}
}

impl Default for PluginSystem {
	fn default() -> Self {
		Self::new()
	}
}
