// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use clap::ValueEnum;
use mochi::project::ProjectConfig;
use mochi_files::import::TextureCompression;
use mochi_files::mpak::MPakWriter;
use owo_colors::OwoColorize;

use crate::compile::{CompileInfo, ScriptTarget};
use crate::exit_panic;


#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum ExportTarget {
	Android,
	/// A folder with the game for this platform
	Desktop,
}

pub struct ExportInfo {
	pub path: PathBuf,
	pub target: ExportTarget,
	pub output: PathBuf,
	pub abi: String,
	pub api_level: u32,
	pub package_id: Option<String>,
	pub runtime_so: Option<PathBuf>,
	pub validation_layer: Option<PathBuf>,
	pub no_compile: bool,
	pub force: bool,
	pub keystore: Option<PathBuf>,
	pub ks_pass: String,
	pub ks_key_alias: String,
	pub key_pass: String,
}

impl ExportInfo {
	pub fn doit(self) {
		match self.target {
			ExportTarget::Android => self.export_android(),
			ExportTarget::Desktop => self.export_desktop(),
		}
	}

	/// The runtime and the pak of the game. Scripts are native code, so only the platform it runs on can be exported.
	fn export_desktop(self) {
		let runtime = std::env::current_exe()
			.map(|exe| exe.with_file_name(format!("mochi-game{}", std::env::consts::EXE_SUFFIX)))
			.unwrap_or_else(|e| exit_panic!("{e}"));
		if !runtime.is_file() {
			exit_panic!("the game runtime is missing: '{}' (build it with `cargo build -p mochi_runtime`)", runtime.display());
		}
		if self.output.is_file() {
			exit_panic!("the output of a desktop export is a folder, but '{}' is a file", self.output.display());
		}
		let config = ProjectConfig::find_project_root(self.path.canonicalize().unwrap_or_else(|_| self.path.clone()))
			.ok_or_else(|| format!("cannot find `mochi.ron` in `{}`", self.path.display()))
			.and_then(|root| ProjectConfig::load(root.join("mochi.ron")))
			.unwrap_or_else(|e| exit_panic!("{e}"));
		let output = self.output.join("game.mpak");
		crate::pack::PackInfo { path: self.path, output, no_compile: self.no_compile, force: self.force }.doit();

		let name: String = config.name.chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_')).collect();
		let name = if name.trim().is_empty() { "game" } else { name.trim() };
		let game = self.output.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
		fs::copy(&runtime, &game).unwrap_or_else(|e| exit_panic!("could not write `{}`: {e}", game.display()));
		eprintln!("{:>12} {}", "Exported".green().bold(), game.display());
	}

	fn export_android(self) {
		let proj_path = self
			.path
			.canonicalize()
			.unwrap_or_else(|e| exit_panic!("path could not be resolved (`{}`): {e}", self.path.display()));

		match self.output.extension().and_then(|e| e.to_str()) {
			Some("apk") => {}
			Some(ext) => exit_panic!("output file is not compatible. expected `.apk` but found `.{ext}`"),
			None => exit_panic!("output file is not compatible. expected `.apk`"),
		}

		let project_dir = ProjectConfig::find_project_root(proj_path.clone())
			.unwrap_or_else(|| exit_panic!("cannot find `mochi.ron` in `{}`", proj_path.display()));
		let config_file = project_dir.join("mochi.ron");
		let config = ProjectConfig::load(&config_file).unwrap_or_else(|e| exit_panic!("{e}"));

		// Locate Android SDK / NDK tools and libmochi_runtime.so template first (scripts link against it)
		let sdk = AndroidSdk::detect();
		let runtime_so = self.resolve_runtime_so(&sdk);
		let ld_lld = sdk.ld_lld();

		// Compile project assets/scenes (ASTC 4x4) and QW scripts (linked against libmochi_runtime.so)
		let qw_target = android_abi_to_qw_target(&self.abi);
		let target_dir = project_dir.join("target");
		let android_target_dir = target_dir.join("android_target");
		if !self.no_compile {
			CompileInfo::compile_project_for_target(
				&project_dir,
				&android_target_dir,
				self.force,
				TextureCompression::Astc4x4,
				ScriptTarget::Android {
					target: qw_target,
					ld_lld: &ld_lld,
					runtime_so: &runtime_so,
				},
			);
		}

		// Pack game.mpak (ASTC 4x4 assets + scenes + mochi.ron + compiled Android .so scripts)
		eprintln!("{:>12} game.mpak for Android ({}, ASTC 4x4)", "Packing".cyan().bold(), self.abi);
		let (mpak_bytes, script_libs) = build_android_mpak(&project_dir, &android_target_dir, &config);

		// Prepare staging workspace
		let stage_dir = target_dir.join("android_export");
		let _ = fs::remove_dir_all(&stage_dir);
		fs::create_dir_all(&stage_dir).unwrap_or_else(|e| exit_panic!("could not create staging dir `{}`: {e}", stage_dir.display()));

		let game_mpak_path = stage_dir.join("game.mpak");
		fs::write(&game_mpak_path, &mpak_bytes).unwrap_or_else(|e| exit_panic!("could not write staged game.mpak: {e}"));

		let package_id = self
			.package_id
			.unwrap_or_else(|| format!("org.qaos.mochi.{}", sanitize_package_segment(&config.name)));

		let manifest_path = stage_dir.join("AndroidManifest.xml");
		let manifest_xml = generate_manifest(&package_id, &config.name, &config.version, self.api_level, sdk.platform_api);
		fs::write(&manifest_path, manifest_xml).unwrap_or_else(|e| exit_panic!("could not write AndroidManifest.xml: {e}"));

		// aapt2 link
		eprintln!("{:>12} AndroidManifest.xml ({package_id})", "Linking".cyan().bold());
		let unaligned_apk = stage_dir.join("unaligned.apk");
		let aligned_apk = stage_dir.join("aligned.apk");

		run_checked(
			Command::new(&sdk.aapt2)
				.arg("link")
				.arg("-I")
				.arg(&sdk.platform_jar)
				.arg("--manifest")
				.arg(&manifest_path)
				.arg("-o")
				.arg(&unaligned_apk),
			"aapt2 link",
		);

		// Collect native libs (libmochi_runtime.so + optional Khronos validation layer + optional libc++_shared.so + compiled QW scripts)
		let mut native_libs: Vec<(String, PathBuf)> = vec![("libmochi_runtime.so".to_string(), runtime_so.clone())];
		let mut libcxx_path = sdk.find_libcxx_if_needed(&runtime_so, &self.abi);

		if let Some(ref layer_so) = self.validation_layer {
			if !layer_so.is_file() {
				exit_panic!("specified --validation-layer not found: '{}'", layer_so.display());
			}
			eprintln!(
				"{:>12} Khronos Vulkan validation layer ({})",
				"Bundling".cyan().bold(),
				layer_so.display()
			);
			if libcxx_path.is_none() {
				libcxx_path = sdk.find_libcxx_if_needed(layer_so, &self.abi);
			}
			native_libs.push(("libVkLayer_khronos_validation.so".to_string(), layer_so.clone()));
		}

		if let Some(libcxx) = libcxx_path {
			native_libs.push(("libc++_shared.so".to_string(), libcxx));
		}
		native_libs.extend(script_libs);

		// Package assets/game.mpak and lib/<abi>/*.so into APK (stored uncompressed)
		eprintln!("{:>12} assets/game.mpak & lib/{}/*.so", "Packaging".cyan().bold(), self.abi);
		package_apk_entries(&unaligned_apk, &game_mpak_path, &self.abi, &native_libs);

		// zipalign (16 KiB .so alignment)
		eprintln!("{:>12} APK (16 KiB page alignment)", "Aligning".cyan().bold());
		run_checked(
			Command::new(&sdk.zipalign)
				.args(["-f", "-P", "16", "4"])
				.arg(&unaligned_apk)
				.arg(&aligned_apk),
			"zipalign",
		);

		// Keystore + apksigner (--v4-signing-enabled false)
		let keystore = match self.keystore {
			Some(ks) => ks,
			None => {
				let default_ks = target_dir.join("android_debug.keystore");
				if !default_ks.is_file() {
					eprintln!("{:>12} debug keystore", "Generating".cyan().bold());
					run_checked(
						Command::new("keytool").args([
							"-genkeypair",
							"-keystore",
							default_ks.to_str().unwrap_or("android_debug.keystore"),
							"-storepass",
							&self.ks_pass,
							"-alias",
							&self.ks_key_alias,
							"-keypass",
							&self.key_pass,
							"-keyalg",
							"RSA",
							"-keysize",
							"2048",
							"-validity",
							"10000",
							"-dname",
							"CN=Android Debug,O=Android,C=US",
						]),
						"keytool",
					);
				}
				default_ks
			}
		};

		if let Some(parent) = self.output.parent()
			&& !parent.as_os_str().is_empty()
		{
			fs::create_dir_all(parent).unwrap_or_else(|e| exit_panic!("could not create output directory `{}`: {e}", parent.display()));
		}

		let idsig = PathBuf::from(format!("{}.idsig", self.output.display()));
		let _ = fs::remove_file(&self.output);
		let _ = fs::remove_file(&idsig);

		eprintln!("{:>12} {}", "Signing".cyan().bold(), self.output.display());
		run_checked(
			Command::new(&sdk.apksigner)
				.arg("sign")
				.args(["--v4-signing-enabled", "false"])
				.arg("--ks")
				.arg(&keystore)
				.arg("--ks-pass")
				.arg(format!("pass:{}", self.ks_pass))
				.arg("--ks-key-alias")
				.arg(&self.ks_key_alias)
				.arg("--key-pass")
				.arg(format!("pass:{}", self.key_pass))
				.arg("--out")
				.arg(&self.output)
				.arg(&aligned_apk),
			"apksigner",
		);

		let _ = fs::remove_dir_all(&stage_dir);
		eprintln!("{:>12} {}", "Finished".green().bold(), self.output.display());
	}

	fn resolve_runtime_so(&self, sdk: &AndroidSdk) -> PathBuf {
		if let Some(ref custom) = self.runtime_so {
			if !custom.is_file() {
				exit_panic!("specified --runtime-so not found: '{}'", custom.display());
			}
			return custom.clone();
		}

		let workspace_root = find_mochi_workspace_root();
		let template_root = workspace_root
			.as_ref()
			.map(|r| r.join("target/export-templates/android"))
			.unwrap_or_else(|| PathBuf::from("target/export-templates/android"));
		let cached_so = template_root.join(&self.abi).join("libmochi_runtime.so");

		if cached_so.is_file() && !self.force {
			eprintln!("{:>12} cached template {}", "Using".cyan().bold(), cached_so.display());
			return cached_so;
		}

		let Some(ws) = workspace_root else {
			exit_panic!("could not locate Mochi workspace to build `mochi_runtime`; pass `--runtime-so <path/to/libmochi_runtime.so>`");
		};

		fs::create_dir_all(&template_root).unwrap_or_else(|e| exit_panic!("could not create template dir `{}`: {e}", template_root.display()));

		eprintln!(
			"{:>12} libmochi_runtime.so ({}, API {}) via cargo-ndk",
			"Building".cyan().bold(),
			self.abi,
			self.api_level
		);

		let mut cmd = Command::new("cargo");
		cmd
			.current_dir(&ws)
			.env("ANDROID_HOME", &sdk.home)
			.env("ANDROID_SDK_ROOT", &sdk.home)
			.env("ANDROID_NDK_HOME", &sdk.ndk_home)
			.env("ANDROID_JAR", &sdk.platform_jar)
			.args(["ndk", "-t", &self.abi, "-P", &self.api_level.to_string(), "-o"])
			.arg(&template_root)
			.args(["build", "-p", "mochi_runtime", "--lib", "--release"]);

		run_checked(&mut cmd, "cargo ndk build mochi_runtime");

		if !cached_so.is_file() {
			exit_panic!("expected `{}` was not produced by cargo-ndk", cached_so.display());
		}

		cached_so
	}
}


fn android_abi_to_qw_target(abi: &str) -> &'static str {
	match abi {
		"arm64-v8a" => "aarch64-linux-android",
		"x86_64" => "x86_64-linux-android",
		"armeabi-v7a" => "armv7-linux-androideabi",
		"x86" => "i686-linux-android",
		_ => "aarch64-linux-android",
	}
}


fn build_android_mpak(project_dir: &Path, target_dir: &Path, config: &ProjectConfig) -> (Vec<u8>, Vec<(String, PathBuf)>) {
	let mut mpak = MPakWriter::default();
	let script_key = |path: &str| Path::new(path).with_extension("so").to_string_lossy().replace('\\', "/");
	let script_libs = crate::pack::push_game_files(&mut mpak, project_dir, target_dir, config, script_key)
		.into_iter()
		.map(|(path, file)| (mochi::script::ScriptSystem::android_script_lib_name(&path), file))
		.collect();
	crate::pack::push_engine_shaders(&mut mpak, &[mochi::rhi::ShaderFormat::Spirv]);
	(mpak.save(), script_libs)
}


fn sanitize_package_segment(name: &str) -> String {
	let mut out = String::new();
	for ch in name.chars() {
		if ch.is_ascii_alphanumeric() {
			out.push(ch.to_ascii_lowercase());
		} else if (ch == '_' || ch == '-' || ch == ' ') && !out.ends_with('_') && !out.is_empty() {
			out.push('_');
		}
	}
	let trimmed = out.trim_matches('_');
	if trimmed.is_empty() || !trimmed.as_bytes()[0].is_ascii_alphabetic() {
		format!("game_{trimmed}")
	} else {
		trimmed.to_string()
	}
}


fn escape_xml(s: &str) -> String {
	s.replace('&', "&amp;")
		.replace('<', "&lt;")
		.replace('>', "&gt;")
		.replace('"', "&quot;")
}


fn generate_manifest(package_id: &str, app_name: &str, version_name: &str, min_sdk: u32, target_sdk: u32) -> String {
	let label = escape_xml(app_name);
	let ver = escape_xml(version_name);
	format!(
		r#"<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android"
    package="{package_id}"
    android:versionCode="1"
    android:versionName="{ver}">

    <uses-sdk
        android:minSdkVersion="{min_sdk}"
        android:targetSdkVersion="{target_sdk}" />

    <uses-feature
        android:name="android.hardware.vulkan.version"
        android:version="0x401000"
        android:required="true" />

    <application
        android:label="{label}"
        android:hasCode="false"
        android:debuggable="true">

        <activity
            android:name="android.app.NativeActivity"
            android:label="{label}"
            android:theme="@android:style/Theme.NoTitleBar.Fullscreen"
            android:screenOrientation="sensorLandscape"
            android:configChanges="orientation|keyboardHidden|screenSize|screenLayout|smallestScreenSize|uiMode"
            android:exported="true">
            <meta-data
                android:name="android.app.lib_name"
                android:value="mochi_runtime" />
            <intent-filter>
                <action android:name="android.intent.action.MAIN" />
                <category android:name="android.intent.category.LAUNCHER" />
            </intent-filter>
        </activity>
    </application>
</manifest>
"#
	)
}


fn package_apk_entries(apk_path: &Path, game_mpak: &Path, abi: &str, native_libs: &[(String, PathBuf)]) {
	let script = r#"
import sys, zipfile
apk_path, mpak_path, abi = sys.argv[1], sys.argv[2], sys.argv[3]
libs = sys.argv[4:]
with zipfile.ZipFile(apk_path, "a") as zf:
    zf.write(mpak_path, "assets/game.mpak", compress_type=zipfile.ZIP_STORED)
    for i in range(0, len(libs), 2):
        name, src = libs[i], libs[i + 1]
        zf.write(src, f"lib/{abi}/{name}", compress_type=zipfile.ZIP_STORED)
"#;

	let mut cmd = Command::new("python3");
	cmd.arg("-c").arg(script).arg(apk_path).arg(game_mpak).arg(abi);
	for (name, path) in native_libs {
		cmd.arg(name).arg(path);
	}
	run_checked(&mut cmd, "APK zip packaging");
}


fn find_mochi_workspace_root() -> Option<PathBuf> {
	// Check compile-time CARGO_MANIFEST_DIR
	let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
	if let Some(root) = manifest_dir.parent().and_then(|p| p.parent())
		&& root.join("crates/mochi_runtime/Cargo.toml").is_file()
	{
		return Some(root.to_path_buf());
	}

	// Walk up from current_exe()
	if let Ok(exe) = std::env::current_exe() {
		let mut cur = exe.parent();
		while let Some(dir) = cur {
			if dir.join("crates/mochi_runtime/Cargo.toml").is_file() {
				return Some(dir.to_path_buf());
			}
			cur = dir.parent();
		}
	}

	None
}


struct AndroidSdk {
	home: PathBuf,
	ndk_home: PathBuf,
	platform_jar: PathBuf,
	platform_api: u32,
	aapt2: PathBuf,
	zipalign: PathBuf,
	apksigner: PathBuf,
}

impl AndroidSdk {
	fn detect() -> Self {
		let home = std::env::var_os("ANDROID_HOME")
			.or_else(|| std::env::var_os("ANDROID_SDK_ROOT"))
			.map(PathBuf::from)
			.or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Android/Sdk")))
			.unwrap_or_else(|| exit_panic!("ANDROID_HOME is not set and ~/Android/Sdk was not found"));

		if !home.is_dir() {
			exit_panic!("Android SDK directory not found: '{}'", home.display());
		}

		let build_tools = latest_subdir(&home.join("build-tools"))
			.unwrap_or_else(|| exit_panic!("no Android build-tools found under '{}'", home.join("build-tools").display()));

		let (platform_api, platform_dir) = latest_android_platform(&home.join("platforms"))
			.unwrap_or_else(|| exit_panic!("no Android platform found under '{}'", home.join("platforms").display()));
		let platform_jar = platform_dir.join("android.jar");
		if !platform_jar.is_file() {
			exit_panic!("android.jar not found at '{}'", platform_jar.display());
		}

		let ndk_home = std::env::var_os("ANDROID_NDK_HOME")
			.map(PathBuf::from)
			.or_else(|| latest_subdir(&home.join("ndk")))
			.unwrap_or_else(|| exit_panic!("Android NDK not found (set ANDROID_NDK_HOME or install under SDK/ndk)"));

		let aapt2 = build_tools.join("aapt2");
		let zipalign = build_tools.join("zipalign");
		let apksigner = build_tools.join("apksigner");

		Self {
			home,
			ndk_home,
			platform_jar,
			platform_api,
			aapt2,
			zipalign,
			apksigner,
		}
	}

	fn ld_lld(&self) -> PathBuf {
		let host_tag = if cfg!(target_os = "macos") {
			"darwin-x86_64"
		} else if cfg!(target_os = "windows") {
			"windows-x86_64"
		} else {
			"linux-x86_64"
		};
		let bin_name = if cfg!(target_os = "windows") { "ld.lld.exe" } else { "ld.lld" };
		let path = self
			.ndk_home
			.join("toolchains/llvm/prebuilt")
			.join(host_tag)
			.join("bin")
			.join(bin_name);
		if !path.is_file() {
			exit_panic!("Android NDK linker `ld.lld` not found at '{}'", path.display());
		}
		path
	}

	fn find_libcxx_if_needed(&self, so_path: &Path, abi: &str) -> Option<PathBuf> {
		let host_tag = if cfg!(target_os = "macos") {
			"darwin-x86_64"
		} else if cfg!(target_os = "windows") {
			"windows-x86_64"
		} else {
			"linux-x86_64"
		};

		let readelf = self
			.ndk_home
			.join("toolchains/llvm/prebuilt")
			.join(host_tag)
			.join("bin/llvm-readelf");
		let out = Command::new(readelf).arg("-d").arg(so_path).output().ok()?;
		if !String::from_utf8_lossy(&out.stdout).contains("libc++_shared.so") {
			return None;
		}

		let triple = match abi {
			"arm64-v8a" => "aarch64-linux-android",
			"armeabi-v7a" => "arm-linux-androideabi",
			"x86_64" => "x86_64-linux-android",
			"x86" => "i686-linux-android",
			_ => return None,
		};

		let candidate = self
			.ndk_home
			.join("toolchains/llvm/prebuilt")
			.join(host_tag)
			.join("sysroot/usr/lib")
			.join(triple)
			.join("libc++_shared.so");
		candidate.is_file().then_some(candidate)
	}
}


fn latest_subdir(parent: &Path) -> Option<PathBuf> {
	let mut entries: Vec<PathBuf> = fs::read_dir(parent)
		.ok()?
		.flatten()
		.map(|e| e.path())
		.filter(|p| p.is_dir())
		.collect();
	entries.sort();
	entries.pop()
}


fn latest_android_platform(platforms_dir: &Path) -> Option<(u32, PathBuf)> {
	let mut best: Option<(u32, PathBuf)> = None;
	for entry in fs::read_dir(platforms_dir).ok()?.flatten() {
		let path = entry.path();
		if !path.is_dir() {
			continue;
		}
		if let Some(name) = path.file_name().and_then(|n| n.to_str())
			&& let Some(num_str) = name.strip_prefix("android-")
			&& let Ok(api) = num_str.parse::<u32>()
			&& best.as_ref().is_none_or(|(b, _)| api > *b)
		{
			best = Some((api, path));
		}
	}
	best
}


fn run_checked(cmd: &mut Command, label: &str) {
	let status = cmd.status().unwrap_or_else(|e| exit_panic!("failed to execute {label}: {e}"));
	if !status.success() {
		exit_panic!("{label} exited with status {status}");
	}
}
