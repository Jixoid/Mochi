// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with QW. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


#[cfg(target_os = "android")]
fn promote_runtime_symbols_global() {
	// Android NativeActivity loads libmochi_runtime.so with RTLD_LOCAL, which hides
	// exported `mochi_*` C-ABI symbols from subsequently dlopen'd QW script `.so`s.
	// Re-opening with RTLD_NOLOAD | RTLD_GLOBAL promotes the existing library handle
	// into the global symbol table without loading a second copy.
	unsafe {
		let handle = libc::dlopen(
			c"libmochi_runtime.so".as_ptr(),
			libc::RTLD_NOW | libc::RTLD_GLOBAL | libc::RTLD_NOLOAD,
		);
		if handle.is_null() {
			eprintln!("[Mochi Runtime Android] Warning: failed to promote libmochi_runtime.so to RTLD_GLOBAL");
		}
	}
}


#[cfg(target_os = "android")]
fn has_khronos_validation_layer() -> bool {
	unsafe {
		let handle = libc::dlopen(
			c"libVkLayer_khronos_validation.so".as_ptr(),
			libc::RTLD_LAZY | libc::RTLD_LOCAL,
		);
		if !handle.is_null() {
			libc::dlclose(handle);
			true
		} else {
			false
		}
	}
}


#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub fn android_main(app: winit::platform::android::activity::AndroidApp) {
	use std::ffi::CStr;
	use winit::platform::android::activity::WindowManagerFlags;

	promote_runtime_symbols_global();
	mochi::except::start();

	let enable_validation = has_khronos_validation_layer();
	if enable_validation {
		mochi::except::mochi_log!("Android: libVkLayer_khronos_validation.so detected, enabling Vulkan validation");
	}

	app.set_window_flags(
		WindowManagerFlags::FULLSCREEN | WindowManagerFlags::LAYOUT_IN_SCREEN,
		WindowManagerFlags::empty(),
	);

	let asset_name: &CStr = c"game.mpak";
	let mut asset = match app.asset_manager().open(asset_name) {
		Some(a) => a,
		None => {
			eprintln!("[Mochi Runtime Android] Fatal: 'assets/game.mpak' not found inside APK");
			return;
		}
	};

	let pak_bytes = match asset.buffer() {
		Ok(slice) => slice.to_vec(),
		Err(err) => {
			eprintln!("[Mochi Runtime Android] Fatal: failed to read 'assets/game.mpak': {err}");
			return;
		}
	};

	let engine = match mochi::core::Engine::from_pak_bytes(pak_bytes, |cfg| {
		cfg.rendering.validation = enable_validation;
	}) {
		Ok(engine) => engine,
		Err(err) => {
			eprintln!("[Mochi Runtime Android] Fatal: failed to initialize engine from game.mpak: {err}");
			return;
		}
	};

	if let Err(err) = engine.run_android(app) {
		eprintln!("[Mochi Runtime Android] Fatal runtime error: {err}");
	}
}
