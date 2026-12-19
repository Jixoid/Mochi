// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

//! The Hub and the editor are separate activities (and processes) of one APK; they talk only through intents.


use jni::objects::{JObject, JString, JValue};
use jni::{JNIEnv, JavaVM};


pub const HUB_ACTIVITY: &str = "org.qaos.nimbus.NimbusActivity";
pub const EDITOR_ACTIVITY: &str = "org.qaos.nimbus.NimbusEditorActivity";


fn with_activity<T>(f: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>) -> jni::errors::Result<T>) -> Result<T, String> {
	let ctx = ndk_context::android_context();
	let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| e.to_string())?;
	let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
	let activity = unsafe { JObject::from_raw(ctx.context().cast()) };
	f(&mut env, &activity).map_err(|e| e.to_string())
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
