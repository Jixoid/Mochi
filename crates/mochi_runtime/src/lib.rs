/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub fn android_main(app: winit::platform::android::activity::AndroidApp) {
	use std::ffi::CStr;
	use winit::platform::android::activity::WindowManagerFlags;

	mochi::except::start();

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

	let engine = match mochi::core::Engine::from_pak_bytes(pak_bytes, |_| {}) {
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
