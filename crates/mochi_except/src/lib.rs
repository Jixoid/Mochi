// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::io::Write;
use std::panic::Location;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{OnceLock, RwLock};
use std::time::Instant;

use owo_colors::OwoColorize;


#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum LogType {
	Verbose = 0,
	Log = 1,
	Display = 2,
	Warning = 3,
	Error = 4,
	Panic = 5,
}

static BOOT: OnceLock<Instant> = OnceLock::new();

static GLOBAL_LEVEL: AtomicU8 = AtomicU8::new(if cfg!(debug_assertions) {
	LogType::Verbose as u8
} else {
	LogType::Display as u8
});

type LogSink = Box<dyn Fn(LogType, &'static str, &str) + Send + Sync>;

static SINK: RwLock<Option<LogSink>> = RwLock::new(None);

/// Also gives every message that is logged to `sink`, with its kind and the tag of its module. The sink must not log.
pub fn set_log_sink(sink: impl Fn(LogType, &'static str, &str) + Send + Sync + 'static) {
	*SINK.write().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(sink));
}

pub fn start() {
	BOOT.get_or_init(Instant::now);
}

pub fn set_log_level(level: LogType) {
	GLOBAL_LEVEL.store(level as u8, Ordering::Relaxed);
}

pub fn get_log_level() -> LogType {
	match GLOBAL_LEVEL.load(Ordering::Relaxed) {
		0 => LogType::Verbose,
		1 => LogType::Log,
		2 => LogType::Display,
		3 => LogType::Warning,
		4 => LogType::Error,
		_ => LogType::Panic,
	}
}

pub fn resolve_module_tag(module_path: &str) -> &'static str {
	let mut parts = module_path.split("::");
	match parts.next().unwrap_or(module_path) {
		"mochi_rhi" => "RHI",
		"mochi_rhi_vulkan" => "RHI.VULKAN",
		"mochi_rhi_directx" => "RHI.DIRECTX",

		"mochi_ahi" => "AHI",
		"mochi_ahi_cpal" => "AHI.CPAL",

		"mochi_phi" => "PHI",
		"mochi_phi_baryon" => "PHI.BARYON",
		"mochi_phi_jolt" => "PHI.JOLT",
		"mochi_phi_physx" => "PHI.PHYSX",

		"mochi_math" => "MATH",
		"mochi_plugin" => "PLUGIN",
		"mochi_except" => "EXCEPT",
		"mochi_files" => "FILES",
		"mochi_input" => "INPUT",
		"mochi_rendering" => "RENDER",
		"mochi_audio" => "AUDIO",
		"mochi_display" => "DISPLAY",
		"mochi_core" => "CORE",
		"mochi_asset" => "ASSET",
		"mochi_script" => "SCRIPT",
		"mochi_material" => "MATERIAL",
		"mochi_ecs" => "ECS",
		"mochi_reflect" => "REFLECT",
		"mochi_animation" => "ANIM",
		"mochi_physics" => "PHYSICS",
		"mochi_cli" => "CLI",
		"mochi_runtime" => "RUNTIME",
		"mochi_studio" => "STUDIO",
		"mochi_self_test" => "TEST",

		"mochi" => match parts.next() {
			Some("rhi") => "RHI",
			Some("ahi") => "AHI",
			Some("phi") => "PHI",
			Some("math") => "MATH",
			Some("core") => "CORE",
			Some("except") => "EXCEPT",
			Some("render" | "rendering") => "RENDER",
			Some("audio") => "AUDIO",
			Some("display") => "DISPLAY",
			Some("input") => "INPUT",
			Some("asset") => "ASSET",
			Some("ecs") => "ECS",
			Some("animation") => "ANIM",
			Some("physics") => "PHYSICS",
			Some("script") => "SCRIPT",
			_ => "MOCHI",
		},

		_ => "MOCHI",
	}
}

#[track_caller]
pub fn log(typ: LogType, module_path: &'static str, args: std::fmt::Arguments) {
	if (typ as u8) < GLOBAL_LEVEL.load(Ordering::Relaxed) {
		return;
	}

	let loc = Location::caller();
	let boot = BOOT.get_or_init(Instant::now);
	let elapsed = boot.elapsed();
	let total_ms = elapsed.as_millis();
	let sec = total_ms / 1000;
	let ms = total_ms % 1000;

	let tag = resolve_module_tag(module_path);
	if let Some(sink) = &*SINK.read().unwrap_or_else(|e| e.into_inner()) {
		sink(typ, tag, &args.to_string());
	}
	let file_name = Path::new(loc.file()).file_name().and_then(|s| s.to_str()).unwrap_or(loc.file());

	let sym = match typ {
		LogType::Verbose => 'V',
		LogType::Log => 'L',
		LogType::Display => 'D',
		LogType::Warning => 'W',
		LogType::Error => 'E',
		LogType::Panic => 'P',
	};

	let msg = if (typ as u8) >= (LogType::Warning as u8) {
		format!(
			"{sym} [{sec}.{ms:03}] @{tag} {args}\n\
			├─> mod: {module_path}\n\
			╰─> file: {file_name}:{line}:{column}",
			line = loc.line(),
			column = loc.column(),
		)
	} else {
		format!("{sym} [{sec}.{ms:03}] @{tag} {args}")
	};

	let stderr = std::io::stderr();
	let mut lock = stderr.lock();

	let msg = match typ {
		LogType::Log | LogType::Verbose => msg.bold().bright_black().to_string(),
		LogType::Display => msg.to_string(),
		LogType::Warning => msg.bold().yellow().to_string(),
		LogType::Error | LogType::Panic => msg.bold().red().to_string(),
	};

	let _ = writeln!(lock, "{msg}");
}

#[track_caller]
pub fn log_panic(module_path: &'static str, args: std::fmt::Arguments) -> ! {
	log(LogType::Panic, module_path, args);
	panic!("{args}");
}


#[macro_export]
macro_rules! mochi_panic {
	($($arg:tt)+) => {
		$crate::log_panic(module_path!(), format_args!($($arg)+))
	};
}

#[macro_export]
macro_rules! mochi_error {
	($($arg:tt)+) => {
		$crate::log($crate::LogType::Error, module_path!(), format_args!($($arg)+))
	};
}

#[macro_export]
macro_rules! mochi_warn {
	($($arg:tt)+) => {
		$crate::log($crate::LogType::Warning, module_path!(), format_args!($($arg)+))
	};
}

#[macro_export]
macro_rules! mochi_disp {
	($($arg:tt)+) => {
		$crate::log($crate::LogType::Display, module_path!(), format_args!($($arg)+))
	};
}

#[macro_export]
macro_rules! mochi_log {
	($($arg:tt)+) => {
		$crate::log($crate::LogType::Log, module_path!(), format_args!($($arg)+))
	};
}

#[macro_export]
macro_rules! mochi_verb {
	($($arg:tt)+) => {
		if cfg!(debug_assertions) {
			$crate::log($crate::LogType::Verbose, module_path!(), format_args!($($arg)+))
		}
	};
}

/// Shared downcasting helper trait for trait-object backends (RHI, AHI, PHI).
pub trait AsAny: std::any::Any {
	fn as_any(&self) -> &dyn std::any::Any;
	fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
}

impl<T: std::any::Any> AsAny for T {
	fn as_any(&self) -> &dyn std::any::Any {
		self
	}

	fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
		self
	}
}
