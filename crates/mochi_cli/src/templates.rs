// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın
//! Export templates: the engine built for a platform, which an export puts next to the game. They come from the GitHub
//! release of this version, or are built from the source code where this is a Mochi that no release has.


use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use mochi::project::{Platform, UserDirs};
use owo_colors::OwoColorize;
use sha2::{Digest, Sha256};


const VERSION: &str = env!("CARGO_PKG_VERSION");
const RELEASES: &str = "https://github.com/Jixoid/Mochi/releases/download";
/// Another place with the files of a release: a mirror, or `file://` and a folder.
const RELEASE_URL: &str = "MOCHI_TEMPLATE_URL";
/// The parts of the source code that end up in a game or decide what it can load. `Cargo.lock` is not one of them: it
/// also changes with what only the tools use.
const ENGINE_SOURCES: [&str; 4] = ["Cargo.toml", "src", "crates", "res"];
/// The crates that no game has.
const TOOL_CRATES: [&str; 10] = [
	"mochi_cli",
	"mochi_editor",
	"mochi_hub",
	"mochi_mcp",
	"mochi_nimbus",
	"mochi_paint",
	"mochi_plugin",
	"mochi_self_test",
	"mochi_server",
	"mochi_studio",
];
const DRIVER_SOURCES: &str = "packaging/android/adreno-driver";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Template {
	Linux,
	Windows,
	AndroidArm64,
	AndroidX64,
	/// The Turnip driver, what loads it, and their licenses.
	AdrenoDriver,
}

impl Template {
	pub(crate) fn for_android(abi: &str) -> Result<Self, String> {
		match abi {
			"arm64-v8a" => Ok(Self::AndroidArm64),
			"x86_64" => Ok(Self::AndroidX64),
			_ => Err(format!("Android games are exported for arm64-v8a and x86_64, not for {abi}")),
		}
	}

	fn id(self) -> &'static str {
		match self {
			Self::Linux => "x86_64-unknown-linux-gnu",
			Self::Windows => "x86_64-pc-windows-msvc",
			Self::AndroidArm64 => "aarch64-linux-android",
			Self::AndroidX64 => "x86_64-linux-android",
			Self::AdrenoDriver => "adreno-driver",
		}
	}

	/// The file that every template of the kind has.
	pub(crate) fn main_file(self) -> &'static str {
		match self {
			Self::Linux => "mochi-game",
			Self::Windows => "mochi-game.exe",
			Self::AndroidArm64 | Self::AndroidX64 => "libmochi_runtime.so",
			Self::AdrenoDriver => "libmochi_vulkan.so",
		}
	}

	fn is_for_host(self) -> bool {
		match self {
			Self::Linux => Platform::host() == Some(Platform::Linux),
			Self::Windows => Platform::host() == Some(Platform::Windows),
			_ => false,
		}
	}

	/// The name of its file in the release `tag`.
	fn archive(self, tag: &str) -> String {
		format!("mochi-{tag}-template-{}.zip", self.id())
	}

	/// What stops [`Template::folder`] on this computer.
	pub(crate) fn missing(self) -> Vec<String> {
		match self.changed_source() {
			Some(source) => self.missing_to_build(&source),
			None if self.present().is_some() || in_path("curl") => Vec::new(),
			None => vec!["curl is not installed; it downloads the engine for the export".into()],
		}
	}

	/// The folder with the files of the template. It is downloaded or built if needed.
	pub(crate) fn folder(self) -> Result<PathBuf, String> {
		if let Some(source) = self.changed_source() {
			return self.build(&source);
		}
		if let Some(folder) = self.present() {
			return Ok(folder);
		}
		self.download().or_else(|e| match engine_source() {
			Some(source) if self == Self::AdrenoDriver => self.build(&source).map_err(|build| format!("{e}. {build}")),
			Some(source) => {
				eprintln!("{:>12} {e}; the engine is built instead", "Warning".yellow().bold());
				self.build(&source)
			}
			None => Err(e),
		})
	}

	/// The source code on this computer, if this template of the release with the same version would not fit it.
	fn changed_source(self) -> Option<PathBuf> {
		let source = engine_source()?;
		let mut git = Command::new("git");
		git.arg("-C").arg(&source).args(["diff", "--quiet", &format!("v{VERSION}"), "--"]);
		if self == Self::AdrenoDriver {
			git.arg(DRIVER_SOURCES);
		} else {
			git.args(ENGINE_SOURCES).args(TOOL_CRATES.map(|name| format!(":(exclude)crates/{name}")));
		}
		let is_release = git.stderr(Stdio::null()).status().is_ok_and(|status| status.success());
		(!is_release).then_some(source)
	}

	/// The folder of the template if nothing has to be downloaded or built for it.
	fn present(self) -> Option<PathBuf> {
		let built = || engine_source().filter(|_| self == Self::AdrenoDriver).and_then(|source| self.build(&source).ok());
		self.bundled().or_else(|| self.installed()).or_else(built)
	}

	/// The folder of this program, where a release has the engine for its own platform.
	fn bundled(self) -> Option<PathBuf> {
		let folder = std::env::current_exe().ok()?.parent()?.to_path_buf();
		(self.is_for_host() && folder.join(self.main_file()).is_file()).then_some(folder)
	}

	fn install_folder(self) -> Result<PathBuf, String> {
		let dirs = UserDirs::for_app("Mochi").ok_or("this computer gives no folder for the data of its user")?;
		Ok(dirs.data().join("templates").join(VERSION).join(self.id()))
	}

	fn installed(self) -> Option<PathBuf> {
		self.install_folder().ok().filter(|folder| folder.join(self.main_file()).is_file())
	}

	fn download(self) -> Result<PathBuf, String> {
		let folder = self.install_folder()?;
		let parent = folder.parent().ok_or("the template folder has no parent")?;
		fs::create_dir_all(parent).map_err(|e| format!("could not create `{}`: {e}", parent.display()))?;
		// Another export may load the same template, so it appears in its place only when it is complete.
		let work = parent.join(format!(".{}-{}", self.id(), std::process::id()));
		let _ = fs::remove_dir_all(&work);
		let result = self.download_into(&work).and_then(|files| {
			let _ = fs::remove_dir_all(&folder);
			fs::rename(&files, &folder).or_else(|e| if self.installed().is_some() { Ok(()) } else { Err(e) }).map_err(|e| e.to_string())
		});
		let _ = fs::remove_dir_all(&work);
		result.map(|()| folder)
	}

	fn download_into(self, work: &Path) -> Result<PathBuf, String> {
		let files = work.join("files");
		fs::create_dir_all(&files).map_err(|e| format!("could not create `{}`: {e}", files.display()))?;
		let tag = format!("v{VERSION}");
		let base = std::env::var(RELEASE_URL).unwrap_or_else(|_| format!("{RELEASES}/{tag}"));
		let name = self.archive(&tag);
		eprintln!("{:>12} {name}", "Downloading".cyan().bold());
		let (archive, sums) = (work.join(&name), work.join("SHA256SUMS.txt"));
		fetch(&format!("{base}/SHA256SUMS.txt"), &sums, false)
			.and_then(|()| fetch(&format!("{base}/{name}"), &archive, true))
			.map_err(|e| format!("could not download the export template {name} of Mochi {VERSION}: {e}"))?;
		let sums = fs::read_to_string(&sums).map_err(|e| e.to_string())?;
		let data = fs::read(&archive).map_err(|e| e.to_string())?;
		check_sum(&sums, &name, &data)?;
		unpack(&data, &files).map_err(|e| format!("could not unpack {name}: {e}"))?;
		if !files.join(self.main_file()).is_file() {
			return Err(format!("{name} has no {}", self.main_file()));
		}
		Ok(files)
	}

	fn missing_to_build(self, source: &Path) -> Vec<String> {
		let mut missing = Vec::new();
		let tool = match self {
			Self::AndroidArm64 | Self::AndroidX64 => "cargo-ndk",
			Self::Windows if cfg!(target_os = "linux") => "cargo-xwin",
			Self::Linux | Self::Windows if self.is_for_host() => "cargo",
			Self::Linux | Self::Windows => return vec![self.cannot_build()],
			Self::AdrenoDriver => return self.build(source).err().into_iter().collect(),
		};
		if !in_path(tool) {
			missing.push(match tool {
				"cargo" => "Rust is not installed; the engine is built from its source code".to_string(),
				_ => format!("{tool} is not installed: run `cargo install {tool}`"),
			});
		}
		let sysroot = Command::new("rustc").current_dir(source).args(["--print", "sysroot"]).output();
		let sysroot = sysroot.map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string()).unwrap_or_default();
		if !Path::new(&sysroot).join("lib/rustlib").join(self.id()).is_dir() {
			let id = self.id();
			missing.push(format!("Rust cannot build for {id} yet: run `rustup target add {id}` in the folder of Mochi"));
		}
		missing
	}

	fn cannot_build(self) -> String {
		format!(
			"The source code of this Mochi differs from the release {VERSION}, and {} for it cannot be built on this system; give one with --template",
			self.main_file()
		)
	}

	/// Cargo builds only what changed.
	fn build(self, source: &Path) -> Result<PathBuf, String> {
		let templates = source.join("target/export-templates/android");
		let mut cargo = Command::new("cargo");
		cargo.current_dir(source);
		let folder = match self {
			Self::AdrenoDriver => {
				let folder = templates.join("adreno-driver");
				if !folder.join(self.main_file()).is_file() {
					return Err("The driver for Adreno GPUs is not built yet: run `packaging/android/adreno-driver/build.sh` in the folder of Mochi".into());
				}
				return Ok(folder);
			}
			Self::AndroidArm64 | Self::AndroidX64 => {
				let sdk = crate::export::AndroidSdk::detect()?;
				let abi = if self == Self::AndroidArm64 { "arm64-v8a" } else { "x86_64" };
				cargo.env("ANDROID_HOME", &sdk.home).env("ANDROID_SDK_ROOT", &sdk.home);
				cargo.env("ANDROID_NDK_HOME", &sdk.ndk_home).env("ANDROID_NDK_ROOT", &sdk.ndk_home).env("ANDROID_JAR", &sdk.platform_jar);
				cargo.args(["ndk", "-t", abi, "-P", ANDROID_API, "-o"]).arg(&templates);
				cargo.args(["build", "-p", "mochi_runtime", "--lib", "--release"]);
				templates.join(abi)
			}
			Self::Windows if cfg!(target_os = "linux") => {
				cargo.args(["xwin", "build", "--release", "-p", "mochi_runtime", "--bin", "mochi-game", "--target", self.id()]);
				source.join("target").join(self.id()).join("release")
			}
			Self::Linux | Self::Windows if self.is_for_host() => {
				cargo.args(["build", "--release", "-p", "mochi_runtime", "--bin", "mochi-game"]);
				source.join("target/release")
			}
			Self::Linux | Self::Windows => return Err(self.cannot_build()),
		};
		eprintln!("{:>12} {} for {} from its source code", "Building".cyan().bold(), self.main_file(), self.id());
		let status = cargo.status().map_err(|e| format!("could not run cargo: {e}"))?;
		if !status.success() {
			return Err(format!("the engine could not be built for {} ({status})", self.id()));
		}
		let file = folder.join(self.main_file());
		if file.is_file() { Ok(folder) } else { Err(format!("the build did not make `{}`", file.display())) }
	}
}

/// The oldest Android that the engine is built for.
const ANDROID_API: &str = "29";

/// The source code of this Mochi if it was built from it on this computer.
fn engine_source() -> Option<PathBuf> {
	let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent()?.parent()?;
	root.join("crates/mochi_runtime/Cargo.toml").is_file().then(|| root.to_path_buf())
}

pub(crate) fn in_path(program: &str) -> bool {
	let file = format!("{program}{}", std::env::consts::EXE_SUFFIX);
	std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(&file).is_file()))
}

fn fetch(url: &str, file: &Path, with_progress: bool) -> Result<(), String> {
	let mut curl = Command::new("curl");
	curl.args(["--fail", "--location", "--proto-redir", "=https", "--retry", "3", "--connect-timeout", "20"]);
	if with_progress && std::io::stderr().is_terminal() {
		curl.arg("--progress-bar");
	} else {
		curl.args(["--silent", "--show-error"]);
	}
	let status = curl.arg("--output").arg(file).arg(url).stdin(Stdio::null()).status().map_err(|e| format!("could not run curl: {e}"))?;
	match status.code() {
		Some(0) => Ok(()),
		Some(22) => Err("the release does not have it".into()),
		_ => Err(format!("curl failed ({status})")),
	}
}

/// Compares `data` with its line in the output of `sha256sum`.
fn check_sum(sums: &str, name: &str, data: &[u8]) -> Result<(), String> {
	let expected = sums.lines().filter_map(|line| line.split_once(char::is_whitespace)).find(|(_, file)| file.trim_start_matches([' ', '*']) == name);
	let (expected, _) = expected.ok_or_else(|| format!("SHA256SUMS.txt does not list {name}"))?;
	let actual: String = Sha256::digest(data).iter().map(|byte| format!("{byte:02x}")).collect();
	if actual.eq_ignore_ascii_case(expected) { Ok(()) } else { Err(format!("{name} is damaged: its checksum is {actual}, not {expected}")) }
}

fn unpack(archive: &[u8], folder: &Path) -> Result<(), String> {
	let mut archive = zip::ZipArchive::new(std::io::Cursor::new(archive)).map_err(|e| e.to_string())?;
	archive.extract(folder).map_err(|e| e.to_string())
}


#[cfg(test)]
mod tests {
	use std::io::Write;

	use super::*;

	#[test]
	fn no_crate_of_a_game_needs_a_tool_crate() {
		let crates = engine_source().unwrap().join("crates");
		for name in TOOL_CRATES {
			assert!(crates.join(name).is_dir(), "{name} is gone");
		}
		for entry in fs::read_dir(crates).unwrap() {
			let folder = entry.unwrap().path();
			let name = folder.file_name().unwrap().to_str().unwrap();
			if TOOL_CRATES.contains(&name) {
				continue;
			}
			let manifest = fs::read_to_string(folder.join("Cargo.toml")).unwrap();
			let mut keys = manifest.lines().filter_map(|line| line.split(['.', ' ', '=']).next());
			assert_eq!(keys.find(|key| TOOL_CRATES.contains(key)), None, "{name} is part of games");
		}
	}

	#[test]
	fn sums_are_found_by_name_and_compared() {
		// Of "abc".
		let sum = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
		let sums = format!("00  b.zip\n{sum}  a.zip\n{sum} *c.zip\n");
		assert_eq!(check_sum(&sums, "a.zip", b"abc"), Ok(()));
		assert_eq!(check_sum(&sums, "c.zip", b"abc"), Ok(()));
		assert!(check_sum(&sums, "a.zip", b"abd").unwrap_err().contains("damaged"));
		assert!(check_sum(&sums, "b.zip", b"abc").is_err());
		assert!(check_sum(&sums, "zip", b"abc").unwrap_err().contains("does not list"));
	}

	#[test]
	fn archives_are_unpacked_and_stay_in_their_folder() {
		let pack = |name: &str| {
			let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
			zip.start_file(name, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
			zip.write_all(b"game").unwrap();
			zip.finish().unwrap().into_inner()
		};
		let root = std::env::temp_dir().join(format!("mochi_template_test_{}", std::process::id()));
		let folder = root.join("in");
		fs::create_dir_all(&folder).unwrap();
		unpack(&pack("mochi-game"), &folder).unwrap();
		assert_eq!(fs::read(folder.join("mochi-game")).unwrap(), b"game");
		let _ = unpack(&pack("../outside"), &folder);
		assert!(!root.join("outside").exists());
		let _ = fs::remove_dir_all(&root);
	}
}
