// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

//! Runs the game of an Android package.


use std::error::Error;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use jni::objects::{JObject, JValue};
use jni::{JNIEnv, JavaVM};
use winit::platform::android::activity::{AndroidApp, WindowManagerFlags};


static APP: OnceLock<AndroidApp> = OnceLock::new();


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
			mochi::except::mochi_warn!("Android: scripts cannot find the engine's functions");
		}
	}
}

fn has_khronos_validation_layer() -> bool {
	unsafe {
		let handle = libc::dlopen(c"libVkLayer_khronos_validation.so".as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
		if !handle.is_null() {
			libc::dlclose(handle);
			true
		} else {
			false
		}
	}
}

#[unsafe(no_mangle)]
pub fn android_main(app: AndroidApp) {
	mochi::except::start();
	promote_runtime_symbols_global();
	let _ = APP.set(app.clone());

	let game = std::thread::current().id();
	let report = std::panic::take_hook();
	std::panic::set_hook(Box::new(move |info| {
		report(info);
		if std::thread::current().id() == game {
			show_and_exit("The game stopped", &info.to_string(), || std::thread::sleep(WAIT));
		}
	}));

	app.set_window_flags(
		WindowManagerFlags::FULLSCREEN | WindowManagerFlags::LAYOUT_IN_SCREEN,
		WindowManagerFlags::empty(),
	);
	if let Err(e) = run(&app) {
		mochi::except::mochi_error!("Android: the game could not start: {e}");
		// The system waits for answers to its events.
		show_and_exit("The game could not start", &e.to_string(), || app.poll_events(Some(WAIT), |_| {}));
	}
}

fn run(app: &AndroidApp) -> Result<(), Box<dyn Error>> {
	let validation = has_khronos_validation_layer();
	if validation {
		mochi::except::mochi_log!("Android: libVkLayer_khronos_validation.so detected, enabling Vulkan validation");
	}
	let mut asset = app.asset_manager().open(c"game.mpak").ok_or("the package has no `assets/game.mpak`")?;
	let pak = asset.buffer().map_err(|e| format!("`assets/game.mpak` cannot be read: {e}"))?.to_vec();
	drop(asset);
	mochi::core::Engine::from_pak_bytes(pak, |cfg| cfg.rendering.validation = validation)?.run_android(app.clone())
}


const WAIT: Duration = Duration::from_millis(50);

/// Shows `text` until the user closes it, then ends the process.
fn show_and_exit(title: &str, text: &str, mut wait: impl FnMut()) -> ! {
	let closed = show(title.to_string(), text.to_string());
	while let Err(std::sync::mpsc::TryRecvError::Empty) = closed.try_recv() {
		wait();
	}
	std::process::exit(1);
}

/// Shows a dialog. The channel ends when it is closed.
fn show(title: String, text: String) -> Receiver<()> {
	let (open, closed) = channel();
	std::thread::spawn(move || {
		let _open = open;
		let app = APP.get().unwrap();
		let Ok(vm) = (unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }) else {
			return;
		};
		let Ok(mut env) = vm.attach_current_thread() else {
			return;
		};
		// A dialog belongs to the thread that shows it, which needs a looper.
		if env.call_static_method("android/os/Looper", "prepare", "()V", &[]).is_err() {
			return;
		}
		let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
		// The activity takes dialogs only once it is on the screen.
		for _ in 0..50 {
			match dialog(&mut env, &activity, &title, &text) {
				Ok(dialog) => {
					let Ok(dialog) = env.new_global_ref(dialog) else {
						return;
					};
					std::thread::spawn(move || until_closed(&dialog));
					let _ = env.call_static_method("android/os/Looper", "loop", "()V", &[]);
					return;
				}
				Err(_) => {
					let _ = env.exception_clear();
					std::thread::sleep(Duration::from_millis(100));
				}
			}
		}
	});
	closed
}

fn until_closed(dialog: &jni::objects::GlobalRef) {
	let app = APP.get().unwrap();
	if let Ok(vm) = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }
		&& let Ok(mut env) = vm.attach_current_thread()
	{
		while env.call_method(dialog, "isShowing", "()Z", &[]).and_then(|it| it.z()).unwrap_or(false) {
			std::thread::sleep(WAIT);
		}
	}
	std::process::exit(1);
}

fn dialog<'a>(env: &mut JNIEnv<'a>, activity: &JObject<'_>, title: &str, text: &str) -> jni::errors::Result<JObject<'a>> {
	const SEQUENCE: &str = "(Ljava/lang/CharSequence;)Landroid/app/AlertDialog$Builder;";
	let builder = env.new_object("android/app/AlertDialog$Builder", "(Landroid/content/Context;)V", &[JValue::Object(activity)])?;
	for (method, text) in [("setTitle", title), ("setMessage", text)] {
		let text = env.new_string(text)?;
		env.call_method(&builder, method, SEQUENCE, &[JValue::Object(&text)])?;
	}
	let close = env.new_string("OK")?;
	env.call_method(
		&builder,
		"setPositiveButton",
		"(Ljava/lang/CharSequence;Landroid/content/DialogInterface$OnClickListener;)Landroid/app/AlertDialog$Builder;",
		&[JValue::Object(&close), JValue::Object(&JObject::null())],
	)?;
	env.call_method(&builder, "show", "()Landroid/app/AlertDialog;", &[])?.l()
}
