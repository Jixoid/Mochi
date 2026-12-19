// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

//! The Hub and the editor are separate activities (and processes) of one APK; they talk only through intents.


use std::sync::OnceLock;

use jni::objects::{GlobalRef, JObject, JString, JValue};
use jni::{JNIEnv, JavaVM};


pub const HUB_ACTIVITY: &str = "org.qaos.nimbus.NimbusActivity";
pub const EDITOR_ACTIVITY: &str = "org.qaos.nimbus.NimbusEditorActivity";


static ACTIVITY: OnceLock<(JavaVM, GlobalRef)> = OnceLock::new();


/// Remembers this process's activity (`AndroidApp::vm_as_ptr`, `AndroidApp::activity_as_ptr`); call it first in
/// `android_main`. `ndk_context` holds the Application instead, which cannot start activities or read the intent.
pub fn init(vm: *mut std::ffi::c_void, activity: *mut std::ffi::c_void) -> Result<(), String> {
	if ACTIVITY.get().is_some() {
		return Ok(());
	}
	let vm = unsafe { JavaVM::from_raw(vm.cast()) }.map_err(|e| e.to_string())?;
	let activity = {
		let env = vm.attach_current_thread().map_err(|e| e.to_string())?;
		let local = unsafe { JObject::from_raw(activity.cast()) };
		env.new_global_ref(&local).map_err(|e| e.to_string())?
	};
	let _ = ACTIVITY.set((vm, activity));
	Ok(())
}


fn with_activity<T>(f: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>) -> jni::errors::Result<T>) -> Result<T, String> {
	let (vm, activity) = ACTIVITY.get().ok_or("mochi_nimbus::android::init was not called")?;
	let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
	match f(&mut env, activity.as_obj()) {
		Ok(value) => Ok(value),
		Err(jni::errors::Error::JavaException) => Err(take_exception(&mut env)),
		Err(e) => Err(e.to_string()),
	}
}

/// Clears the pending Java exception and returns its `toString()`.
fn take_exception(env: &mut JNIEnv<'_>) -> String {
	let Ok(exception) = env.exception_occurred() else {
		return "Java exception was thrown".into();
	};
	let _ = env.exception_clear();
	env.call_method(&exception, "toString", "()Ljava/lang/String;", &[])
		.and_then(|v| v.l())
		.and_then(|s| env.get_string(&JString::from(s)).map(String::from))
		.unwrap_or_else(|_| "Java exception was thrown".into())
}

/// Starts `class` (one of this APK's activities) with string extras.
pub fn start_activity(class: &str, extras: &[(&str, &str)]) -> Result<(), String> {
	with_activity(|env, activity| {
		let intent = env.new_object("android/content/Intent", "()V", &[])?;
		let class = env.new_string(class)?;
		env.call_method(
			&intent,
			"setClassName",
			"(Landroid/content/Context;Ljava/lang/String;)Landroid/content/Intent;",
			&[JValue::Object(activity), JValue::Object(&class)],
		)?;
		for (key, value) in extras {
			let key = env.new_string(key)?;
			let value = env.new_string(value)?;
			env.call_method(
				&intent,
				"putExtra",
				"(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
				&[JValue::Object(&key), JValue::Object(&value)],
			)?;
		}
		env.call_method(activity, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&intent)])?;
		Ok(())
	})
}

/// A string extra of the intent that started this activity.
pub fn intent_extra(key: &str) -> Option<String> {
	with_activity(|env, activity| {
		let intent = env.call_method(activity, "getIntent", "()Landroid/content/Intent;", &[])?.l()?;
		if intent.is_null() {
			return Ok(None);
		}
		let key = env.new_string(key)?;
		let value = env
			.call_method(&intent, "getStringExtra", "(Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(&key)])?
			.l()?;
		if value.is_null() {
			return Ok(None);
		}
		Ok(Some(env.get_string(&JString::from(value))?.into()))
	})
	.ok()
	.flatten()
}

/// Closes this activity; Android shows the one below it (the Hub, for the editor).
pub fn finish_activity() {
	let _ = with_activity(|env, activity| env.call_method(activity, "finish", "()V", &[]).map(|_| ()));
}
