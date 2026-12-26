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

use mochi::project::{Platform, ProjectConfig};
use mochi_files::import::TextureCompression;
use mochi_files::mpak::MPakWriter;
use owo_colors::OwoColorize;

use crate::compile::{CompileInfo, ScriptTarget};
use crate::exit_panic;
use crate::templates::{Template, in_path};


pub struct ExportInfo {
	pub path: PathBuf,
	pub target: Platform,
	pub output: Option<PathBuf>,
	pub check: bool,
	pub abi: Option<String>,
	pub api_level: Option<u32>,
	pub package_id: Option<String>,
	/// A folder with the engine to use instead of the template.
	pub template: Option<PathBuf>,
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
		let start = without_verbatim_prefix(start);
		let project = ProjectConfig::find_project_root(&start).unwrap_or_else(|| exit_panic!("cannot find `mochi.ron` in `{}`", start.display()));
		let config = ProjectConfig::load(project.join("mochi.ron")).unwrap_or_else(|e| exit_panic!("{e}"));
		if self.check {
			let missing = self.missing(&config);
			for line in &missing {
				println!("{line}");
			}
			std::process::exit(i32::from(!missing.is_empty()));
		}
		match self.target {
			Platform::Android => self.export_android(&project, &config),
			Platform::Linux | Platform::Windows => self.export_desktop(&project, &config),
		}
	}

	fn missing(&self, config: &ProjectConfig) -> Vec<String> {
		let mut missing = Vec::new();
		if !in_path("qw") {
			missing.push("The QW compiler (`qw`) is not installed; it compiles scripts and shaders".into());
		}
		match self.target {
			Platform::Android => {
				let settings = &config.export.android;
				missing.extend(AndroidSdk::detect().and_then(|sdk| sdk.ld_lld()).err());
				if !in_path("java") || !in_path("keytool") {
					missing.push("Java (a JDK) is not installed; it signs the game".into());
				}
				match Template::for_android(self.abi.as_deref().unwrap_or(&settings.abi)) {
					Err(e) => missing.push(e),
					Ok(_) if self.template.is_some() => {}
					Ok(template) => missing.extend(template.missing()),
				}
				if settings.adreno_driver {
					missing.extend(Template::AdrenoDriver.missing());
				}
			}
			Platform::Linux | Platform::Windows => {
				if self.target == Platform::Windows && !in_path("dxc") {
					missing.push("The DirectX Shader Compiler (`dxc`) is not installed; games for Windows need its shaders".into());
				}
				if self.template.is_none() {
					missing.extend(desktop_template(self.target).missing());
				}
			}
		}
		missing
	}

	/// The folder with the engine for the game: the given one, or the template.
	fn template_folder(&self, template: Template) -> PathBuf {
		let Some(custom) = &self.template else {
			return template.folder().unwrap_or_else(|e| exit_panic!("{e}"));
		};
		if !custom.join(template.main_file()).is_file() {
			exit_panic!("the template '{}' has no {}", custom.display(), template.main_file());
		}
		custom.clone()
	}

	fn export_desktop(self, project: &Path, config: &ProjectConfig) {
		let folder = self.output.clone().unwrap_or_else(|| project.join(config.export_output(self.target)));
		if folder.is_file() {
			exit_panic!("the output of an export for {} is a folder, but '{}' is a file", self.target.name(), folder.display());
		}
		let template = desktop_template(self.target);
		let engine = self.template_folder(template);
		let is_host = Platform::host() == Some(self.target);
		let compiled = project.join("target").join(if is_host { String::new() } else { format!("{}_target", self.target.id()) });
		if !self.no_compile {
			let script_target = match self.target {
				_ if is_host => ScriptTarget::Host,
				Platform::Windows => ScriptTarget::Desktop { target: "x86_64-pc-windows-gnu", extension: "dll" },
				_ => ScriptTarget::Desktop { target: "x86_64-unknown-linux-gnu", extension: "so" },
			};
			CompileInfo::compile_project_for_target(project, &compiled, self.force, TextureCompression::default(), script_target);
		}
		crate::pack::pack_desktop(project, &compiled, config, self.target, &folder.join("game.mpak"));

		let name: String = config.name.chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_')).collect();
		let name = if name.trim().is_empty() { "game" } else { name.trim() };
		let game = folder.join(if self.target == Platform::Windows { format!("{name}.exe") } else { name.to_string() });
		let copy = |from: &Path, to: &Path| {
			fs::copy(from, to).unwrap_or_else(|e| exit_panic!("could not write `{}`: {e}", to.display()));
		};
		copy(&engine.join(template.main_file()), &game);
		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt;
			fs::set_permissions(&game, fs::Permissions::from_mode(0o755)).unwrap_or_else(|e| exit_panic!("could not make `{}` executable: {e}", game.display()));
		}
		for library in RUNTIME_LIBRARIES.iter().map(|file| engine.join(file)).filter(|file| self.target == Platform::Windows && file.is_file()) {
			copy(&library, &folder.join(library.file_name().unwrap_or_default()));
		}
		eprintln!("{:>12} {}", "Exported".green().bold(), game.display());
	}

	fn export_android(self, project_dir: &Path, config: &ProjectConfig) {
		let settings = &config.export.android;
		let output = self.output.clone().unwrap_or_else(|| project_dir.join(config.export_output(Platform::Android)));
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

		// Scripts are linked against the engine, so it comes first.
		let sdk = AndroidSdk::detect().unwrap_or_else(|e| exit_panic!("{e}"));
		let template = Template::for_android(&abi).unwrap_or_else(|e| exit_panic!("{e}"));
		let runtime_so = self.template_folder(template).join(template.main_file());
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
		// A template brings the one that it was built with.
		let bundled_libcxx = Some(runtime_so.with_file_name("libc++_shared.so")).filter(|file| file.is_file());
		let mut libcxx_path = bundled_libcxx.or_else(|| sdk.find_libcxx_if_needed(&runtime_so, &abi));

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

/// `C:\game` for `\\?\C:\game`, which is how Windows resolves paths and what Java does not open.
fn without_verbatim_prefix(path: PathBuf) -> PathBuf {
	let plain = path.to_str().and_then(|text| text.strip_prefix(r"\\?\")).filter(|text| text.as_bytes().get(1) == Some(&b':'));
	plain.map(PathBuf::from).unwrap_or(path)
}

fn desktop_template(platform: Platform) -> Template {
	if platform == Platform::Windows { Template::Windows } else { Template::Linux }
}

/// What `mochi-game.exe` needs of Visual C++, which not every Windows has.
const RUNTIME_LIBRARIES: [&str; 3] = ["msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll"];

fn adreno_driver_files(abi: &str) -> Result<Vec<PathBuf>, String> {
	if abi != "arm64-v8a" {
		return Err(format!("The driver for Adreno GPUs exists for arm64-v8a only, not for {abi}"));
	}
	let folder = Template::AdrenoDriver.folder()?;
	let files = fs::read_dir(&folder).map_err(|e| format!("could not read `{}`: {e}", folder.display()))?;
	Ok(files.flatten().map(|file| file.path()).collect())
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
	let assets = assets.iter().map(|(name, path)| (format!("assets/{name}"), path));
	let libs = native_libs.iter().map(|(name, path)| (format!("lib/{abi}/{name}"), path));
	let write = || -> Result<(), Box<dyn std::error::Error>> {
		let mut apk = zip::ZipWriter::new_append(fs::OpenOptions::new().read(true).write(true).open(apk_path)?)?;
		for (name, path) in assets.chain(libs) {
			let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
			let mut file = fs::File::open(path)?;
			apk.start_file(name, options.large_file(file.metadata()?.len() > u64::from(u32::MAX)))?;
			std::io::copy(&mut file, &mut apk)?;
		}
		apk.finish()?;
		Ok(())
	};
	write().unwrap_or_else(|e| exit_panic!("could not write the APK: {e}"));
}


pub(crate) struct AndroidSdk {
	pub(crate) home: PathBuf,
	pub(crate) ndk_home: PathBuf,
	pub(crate) platform_jar: PathBuf,
	platform_api: u32,
	aapt2: PathBuf,
	zipalign: PathBuf,
	apksigner: PathBuf,
}

impl AndroidSdk {
	pub(crate) fn detect() -> Result<Self, String> {
		let home = std::env::var_os("ANDROID_HOME")
			.or_else(|| std::env::var_os("ANDROID_SDK_ROOT"))
			.map(PathBuf::from)
			.or_else(|| {
				// Where Android Studio puts it.
				let (variable, folder) = if cfg!(windows) { ("LOCALAPPDATA", "Android/Sdk") } else { ("HOME", "Android/Sdk") };
				std::env::var_os(variable).map(|dir| PathBuf::from(dir).join(folder))
			})
			.ok_or("The Android SDK was not found; set ANDROID_HOME to its folder")?;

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
		let apksigner = build_tools.join(if cfg!(windows) { "apksigner.bat" } else { "apksigner" });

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


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn resolved_windows_paths_become_plain() {
		for (path, plain) in [(r"\\?\C:\game", r"C:\game"), (r"\\?\UNC\pc\game", r"\\?\UNC\pc\game"), ("/home/game", "/home/game")] {
			assert_eq!(without_verbatim_prefix(path.into()), PathBuf::from(plain));
		}
	}
}
