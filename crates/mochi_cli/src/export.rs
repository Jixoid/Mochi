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
	pub output: Option<PathBuf>,
	pub check: bool,
	pub abi: Option<String>,
	pub api_level: Option<u32>,
	pub package_id: Option<String>,
	pub runtime_so: Option<PathBuf>,
	pub validation_layer: Option<PathBuf>,
	pub no_compile: bool,
	pub force: bool,
	pub keystore: Option<PathBuf>,
	pub ks_pass: Option<String>,
	pub ks_key_alias: Option<String>,
	pub key_pass: Option<String>,
}

impl ExportInfo {
	pub fn doit(self) {
		let start = self.path.canonicalize().unwrap_or_else(|e| exit_panic!("path could not be resolved (`{}`): {e}", self.path.display()));
		let project = ProjectConfig::find_project_root(&start).unwrap_or_else(|| exit_panic!("cannot find `mochi.ron` in `{}`", start.display()));
		let config = ProjectConfig::load(project.join("mochi.ron")).unwrap_or_else(|e| exit_panic!("{e}"));
		if self.check {
			let missing = match self.target {
				ExportTarget::Android => {
					let settings = &config.export.android;
					self.missing_for_android(self.abi.as_deref().unwrap_or(&settings.abi), settings.adreno_driver)
				}
				ExportTarget::Desktop => game_runtime().err().into_iter().collect(),
			};
			for line in &missing {
				println!("{line}");
			}
			std::process::exit(i32::from(!missing.is_empty()));
		}
		match self.target {
			ExportTarget::Android => self.export_android(&project, &config),
			ExportTarget::Desktop => self.export_desktop(&project, &config),
		}
	}

	/// What an Android export needs and this computer does not have.
	fn missing_for_android(&self, abi: &str, adreno_driver: bool) -> Vec<String> {
		let mut missing: Vec<String> = AndroidSdk::detect().and_then(|sdk| sdk.ld_lld()).err().into_iter().collect();
		if !in_path("java") || !in_path("keytool") {
			missing.push("Java (a JDK) is not installed; it signs the game".into());
		}
		if !in_path("python3") {
			missing.push("Python 3 is not installed".into());
		}
		if adreno_driver {
			missing.extend(adreno_driver_files(abi).err());
		}
		if self.runtime_so.is_some() || cached_runtime(abi).1.is_file() {
			return missing;
		}
		let Some(workspace) = find_mochi_workspace_root() else {
			missing.push("The source code of Mochi was not found; the engine is built from it for Android".into());
			return missing;
		};
		if !in_path("cargo-ndk") {
			missing.push("cargo-ndk is not installed: run `cargo install cargo-ndk`".into());
		}
		let target = android_abi_to_qw_target(abi);
		let sysroot = Command::new("rustc").current_dir(workspace).args(["--print", "sysroot"]).output();
		let sysroot = sysroot.map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string()).unwrap_or_default();
		if !Path::new(&sysroot).join("lib/rustlib").join(target).is_dir() {
			missing.push(format!("Rust cannot build for {abi} yet: run `rustup target add {target}` in the folder of Mochi"));
		}
		missing
	}

	/// The runtime and the pak of the game. Scripts are native code, so only the platform it runs on can be exported.
	fn export_desktop(self, project: &Path, config: &ProjectConfig) {
		let runtime = game_runtime().unwrap_or_else(|e| exit_panic!("{e}"));
		let folder = self.output.unwrap_or_else(|| project.join(config.desktop_output()));
		if folder.is_file() {
			exit_panic!("the output of a desktop export is a folder, but '{}' is a file", folder.display());
		}
		let output = folder.join("game.mpak");
		crate::pack::PackInfo { path: self.path, output, no_compile: self.no_compile, force: self.force }.doit();

		let name: String = config.name.chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_')).collect();
		let name = if name.trim().is_empty() { "game" } else { name.trim() };
		let game = folder.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
		fs::copy(&runtime, &game).unwrap_or_else(|e| exit_panic!("could not write `{}`: {e}", game.display()));
		eprintln!("{:>12} {}", "Exported".green().bold(), game.display());
	}

	fn export_android(self, project_dir: &Path, config: &ProjectConfig) {
		let settings = &config.export.android;
		let output = self.output.clone().unwrap_or_else(|| project_dir.join(config.android_output()));
		match output.extension().and_then(|e| e.to_str()) {
			Some("apk") => {}
			Some(ext) => exit_panic!("output file is not compatible. expected `.apk` but found `.{ext}`"),
			None => exit_panic!("output file is not compatible. expected `.apk`"),
		}
		let abi = self.abi.clone().unwrap_or_else(|| settings.abi.clone());
		let api_level = self.api_level.unwrap_or(settings.min_api);
		let package_id = self.package_id.clone().unwrap_or_else(|| config.android_package_id());
		mochi::project::check_package_id(&package_id).unwrap_or_else(|e| exit_panic!("{e}"));
		let keystore = self.keystore.clone().or_else(|| config.android_keystore(project_dir));
		let signing = Signing::new(&self, keystore, &settings.key_alias);

		// Locate Android SDK / NDK tools and libmochi_runtime.so template first (scripts link against it)
		let sdk = AndroidSdk::detect().unwrap_or_else(|e| exit_panic!("{e}"));
		let runtime_so = self.resolve_runtime_so(&sdk, &abi, api_level);
		let ld_lld = sdk.ld_lld().unwrap_or_else(|e| exit_panic!("{e}"));

		// Compile project assets/scenes (ASTC 4x4) and QW scripts (linked against libmochi_runtime.so)
		let qw_target = android_abi_to_qw_target(&abi);
		let target_dir = project_dir.join("target");
		let android_target_dir = target_dir.join("android_target");
		if !self.no_compile {
			CompileInfo::compile_project_for_target(
				project_dir,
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
		eprintln!("{:>12} game.mpak for Android ({}, ASTC 4x4)", "Packing".cyan().bold(), abi);
		let (mpak_bytes, script_libs) = build_android_mpak(project_dir, &android_target_dir, config);

		// Prepare staging workspace
		let stage_dir = target_dir.join("android_export");
		let _ = fs::remove_dir_all(&stage_dir);
		fs::create_dir_all(&stage_dir).unwrap_or_else(|e| exit_panic!("could not create staging dir `{}`: {e}", stage_dir.display()));

		let game_mpak_path = stage_dir.join("game.mpak");
		fs::write(&game_mpak_path, &mpak_bytes).unwrap_or_else(|e| exit_panic!("could not write staged game.mpak: {e}"));

		let manifest_path = stage_dir.join("AndroidManifest.xml");
		let manifest_xml = generate_manifest(&Manifest {
			package_id: &package_id,
			app_name: &config.name,
			version_name: &config.version,
			version_code: settings.version_code,
			min_sdk: api_level,
			target_sdk: sdk.platform_api,
			debuggable: signing.keystore.is_none() || self.validation_layer.is_some(),
		});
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
		let mut libcxx_path = sdk.find_libcxx_if_needed(&runtime_so, &abi);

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
				libcxx_path = sdk.find_libcxx_if_needed(layer_so, &abi);
			}
			native_libs.push(("libVkLayer_khronos_validation.so".to_string(), layer_so.clone()));
		}

		if let Some(libcxx) = libcxx_path {
			native_libs.push(("libc++_shared.so".to_string(), libcxx));
		}
		native_libs.extend(script_libs);

		let mut assets = vec![("game.mpak".to_string(), game_mpak_path)];
		if settings.adreno_driver {
			eprintln!("{:>12} the Turnip driver for Adreno GPUs", "Bundling".cyan().bold());
			for file in adreno_driver_files(&abi).unwrap_or_else(|e| exit_panic!("{e}")) {
				let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
				match name.ends_with(".so") {
					true => native_libs.push((name, file)),
					false => assets.push((format!("licenses/{name}"), file)),
				}
			}
		}

		// Package assets/game.mpak and lib/<abi>/*.so into APK (stored uncompressed)
		eprintln!("{:>12} assets/game.mpak & lib/{}/*.so", "Packaging".cyan().bold(), abi);
		package_apk_entries(&unaligned_apk, &assets, &abi, &native_libs);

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
		let keystore = signing.keystore.clone().unwrap_or_else(|| {
			let debug = target_dir.join("android_debug.keystore");
			if !debug.is_file() {
				eprintln!("{:>12} debug keystore", "Generating".cyan().bold());
				let mut keytool = Command::new("keytool");
				keytool.args(["-genkeypair", "-keystore"]).arg(&debug);
				keytool.args(["-storepass", DEBUG_PASSWORD, "-alias", DEBUG_ALIAS, "-keypass", DEBUG_PASSWORD]);
				keytool.args(["-keyalg", "RSA", "-keysize", "2048", "-validity", "10000", "-dname", "CN=Android Debug,O=Android,C=US"]);
				run_checked(&mut keytool, "keytool");
			}
			debug
		});

		if let Some(parent) = output.parent()
			&& !parent.as_os_str().is_empty()
		{
			fs::create_dir_all(parent).unwrap_or_else(|e| exit_panic!("could not create output directory `{}`: {e}", parent.display()));
		}

		let idsig = PathBuf::from(format!("{}.idsig", output.display()));
		let _ = fs::remove_file(&output);
		let _ = fs::remove_file(&idsig);

		eprintln!("{:>12} {}", "Signing".cyan().bold(), output.display());
		run_checked(
			Command::new(&sdk.apksigner)
				.env(KEYSTORE_PASSWORD, &signing.keystore_password)
				.env(KEY_PASSWORD, &signing.key_password)
				.args(["sign", "--v4-signing-enabled", "false", "--ks"])
				.arg(&keystore)
				.args(["--ks-pass", &format!("env:{KEYSTORE_PASSWORD}"), "--ks-key-alias", &signing.alias])
				.args(["--key-pass", &format!("env:{KEY_PASSWORD}"), "--out"])
				.arg(&output)
				.arg(&aligned_apk),
			"apksigner",
		);

		let _ = fs::remove_dir_all(&stage_dir);
		eprintln!("{:>12} {}", "Finished".green().bold(), output.display());
	}

	fn resolve_runtime_so(&self, sdk: &AndroidSdk, abi: &str, api_level: u32) -> PathBuf {
		if let Some(ref custom) = self.runtime_so {
			if !custom.is_file() {
				exit_panic!("specified --runtime-so not found: '{}'", custom.display());
			}
			return custom.clone();
		}

		let (template_root, cached_so) = cached_runtime(abi);
		// Cargo builds only what changed, so a cached one is used as it is only where it cannot be built.
		if cached_so.is_file() && !in_path("cargo-ndk") {
			eprintln!("{:>12} cached template {}", "Using".cyan().bold(), cached_so.display());
			return cached_so;
		}

		let Some(ws) = find_mochi_workspace_root() else {
			exit_panic!("could not locate Mochi workspace to build `mochi_runtime`; pass `--runtime-so <path/to/libmochi_runtime.so>`");
		};

		fs::create_dir_all(&template_root).unwrap_or_else(|e| exit_panic!("could not create template dir `{}`: {e}", template_root.display()));

		eprintln!(
			"{:>12} libmochi_runtime.so ({}, API {}) via cargo-ndk",
			"Building".cyan().bold(),
			abi,
			api_level
		);

		let mut cmd = Command::new("cargo");
		cmd
			.current_dir(&ws)
			.env("ANDROID_HOME", &sdk.home)
			.env("ANDROID_SDK_ROOT", &sdk.home)
			.env("ANDROID_NDK_HOME", &sdk.ndk_home)
			.env("ANDROID_NDK_ROOT", &sdk.ndk_home)
			.env("ANDROID_JAR", &sdk.platform_jar)
			.args(["ndk", "-t", abi, "-P", &api_level.to_string(), "-o"])
			.arg(&template_root)
			.args(["build", "-p", "mochi_runtime", "--lib", "--release"]);

		run_checked(&mut cmd, "cargo ndk build mochi_runtime");

		if !cached_so.is_file() {
			exit_panic!("expected `{}` was not produced by cargo-ndk", cached_so.display());
		}

		cached_so
	}
}


const DEBUG_PASSWORD: &str = "android";
const DEBUG_ALIAS: &str = "androiddebugkey";
const KEYSTORE_PASSWORD: &str = "MOCHI_KEYSTORE_PASSWORD";
const KEY_PASSWORD: &str = "MOCHI_KEY_PASSWORD";

/// The key that signs the game; without a keystore the debug key.
struct Signing {
	keystore: Option<PathBuf>,
	keystore_password: String,
	alias: String,
	key_password: String,
}

impl Signing {
	fn new(info: &ExportInfo, keystore: Option<PathBuf>, alias: &str) -> Self {
		let Some(keystore) = keystore else {
			return Self { keystore: None, keystore_password: DEBUG_PASSWORD.into(), alias: DEBUG_ALIAS.into(), key_password: DEBUG_PASSWORD.into() };
		};
		if !keystore.is_file() {
			exit_panic!("the keystore '{}' does not exist", keystore.display());
		}
		let set = |flag: &Option<String>, name: &str| flag.clone().or_else(|| std::env::var(name).ok()).filter(|value| !value.is_empty());
		let Some(keystore_password) = set(&info.ks_pass, KEYSTORE_PASSWORD) else {
			exit_panic!("the keystore needs its password, in `{KEYSTORE_PASSWORD}` or with --ks-pass");
		};
		let alias = info.ks_key_alias.clone().unwrap_or_else(|| alias.trim().to_string());
		if alias.is_empty() {
			exit_panic!("the alias of the key in the keystore is not set");
		}
		let key_password = set(&info.key_pass, KEY_PASSWORD).unwrap_or_else(|| keystore_password.clone());
		Self { keystore: Some(keystore), keystore_password, alias, key_password }
	}
}

fn game_runtime() -> Result<PathBuf, String> {
	let exe = std::env::current_exe().map_err(|e| e.to_string())?;
	let runtime = exe.with_file_name(format!("mochi-game{}", std::env::consts::EXE_SUFFIX));
	if runtime.is_file() {
		return Ok(runtime);
	}
	Err(format!("the game runtime is missing: '{}' (build it with `cargo build -p mochi_runtime`)", runtime.display()))
}

/// The folder of the engine built for Android, and its file for `abi`.
fn cached_runtime(abi: &str) -> (PathBuf, PathBuf) {
	let folder = find_mochi_workspace_root().unwrap_or_default().join("target/export-templates/android");
	let file = folder.join(abi).join("libmochi_runtime.so");
	(folder, file)
}

/// The Turnip driver, what loads it, and their licenses.
fn adreno_driver_files(abi: &str) -> Result<Vec<PathBuf>, String> {
	if abi != "arm64-v8a" {
		return Err(format!("The driver for Adreno GPUs exists for arm64-v8a only, not for {abi}"));
	}
	let folder = cached_runtime(abi).0.join("adreno-driver");
	let files: Vec<_> = fs::read_dir(&folder).into_iter().flatten().flatten().map(|file| file.path()).collect();
	if !files.iter().any(|file| file.ends_with("libmochi_vulkan.so")) {
		return Err("The driver for Adreno GPUs is not built yet: run `packaging/android/adreno-driver/build.sh` in the folder of Mochi".into());
	}
	Ok(files)
}

fn in_path(program: &str) -> bool {
	let file = format!("{program}{}", std::env::consts::EXE_SUFFIX);
	std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(&file).is_file()))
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


fn escape_xml(s: &str) -> String {
	s.replace('&', "&amp;")
		.replace('<', "&lt;")
		.replace('>', "&gt;")
		.replace('"', "&quot;")
}


struct Manifest<'a> {
	package_id: &'a str,
	app_name: &'a str,
	version_name: &'a str,
	version_code: u32,
	min_sdk: u32,
	target_sdk: u32,
	debuggable: bool,
}

fn generate_manifest(manifest: &Manifest) -> String {
	let &Manifest { package_id, app_name, version_name, version_code, min_sdk, target_sdk, debuggable } = manifest;
	let label = escape_xml(app_name);
	let ver = escape_xml(version_name);
	format!(
		r#"<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android"
    package="{package_id}"
    android:versionCode="{version_code}"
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
        android:extractNativeLibs="true"
        android:debuggable="{debuggable}">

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


fn package_apk_entries(apk_path: &Path, assets: &[(String, PathBuf)], abi: &str, native_libs: &[(String, PathBuf)]) {
	let script = r#"
import sys, zipfile
files = sys.argv[2:]
with zipfile.ZipFile(sys.argv[1], "a") as zf:
    for i in range(0, len(files), 2):
        zf.write(files[i + 1], files[i], compress_type=zipfile.ZIP_STORED)
"#;

	let mut cmd = Command::new("python3");
	cmd.arg("-c").arg(script).arg(apk_path);
	for (name, path) in assets {
		cmd.arg(format!("assets/{name}")).arg(path);
	}
	for (name, path) in native_libs {
		cmd.arg(format!("lib/{abi}/{name}")).arg(path);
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
	fn detect() -> Result<Self, String> {
		let home = std::env::var_os("ANDROID_HOME")
			.or_else(|| std::env::var_os("ANDROID_SDK_ROOT"))
			.map(PathBuf::from)
			.or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Android/Sdk")))
			.ok_or("ANDROID_HOME is not set and ~/Android/Sdk was not found")?;

		if !home.is_dir() {
			return Err(format!("Android SDK directory not found: '{}'", home.display()));
		}

		let build_tools = latest_subdir(&home.join("build-tools"))
			.ok_or_else(|| format!("no Android build-tools found under '{}'", home.join("build-tools").display()))?;

		let (platform_api, platform_dir) = latest_android_platform(&home.join("platforms"))
			.ok_or_else(|| format!("no Android platform found under '{}'", home.join("platforms").display()))?;
		let platform_jar = platform_dir.join("android.jar");
		if !platform_jar.is_file() {
			return Err(format!("android.jar not found at '{}'", platform_jar.display()));
		}

		let ndk_home = std::env::var_os("ANDROID_NDK_HOME")
			.map(PathBuf::from)
			.or_else(|| latest_subdir(&home.join("ndk")))
			.ok_or("Android NDK not found (set ANDROID_NDK_HOME or install under SDK/ndk)")?;

		let aapt2 = build_tools.join("aapt2");
		let zipalign = build_tools.join("zipalign");
		let apksigner = build_tools.join("apksigner");

		Ok(Self {
			home,
			ndk_home,
			platform_jar,
			platform_api,
			aapt2,
			zipalign,
			apksigner,
		})
	}

	fn ld_lld(&self) -> Result<PathBuf, String> {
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
			return Err(format!("Android NDK linker `ld.lld` not found at '{}'", path.display()));
		}
		Ok(path)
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
