// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın



use mochi_asset::AssetManager;
use mochi_except::mochi_log;
use mochi_project::UserDirs;
use mochi_rendering::shaders::{self, ShaderCache, ShaderLibrary, ShaderProgress};
use mochi_rhi::ShaderFormat;


/// The engine shader cache of this user: `<cache>/shaders` of the Mochi tools.
pub fn engine_shader_cache() -> Result<ShaderCache, String> {
	UserDirs::for_app("Mochi")
		.map(|dirs| ShaderCache::new(dirs.cache().join("shaders")))
		.ok_or_else(|| "this platform has no user cache folder for engine shaders".to_string())
}

/// Compiles (or takes from the cache) the engine shaders for `formats` and makes them this process's engine shaders.
pub fn prepare_engine_shaders(formats: &[ShaderFormat], progress: &(dyn Fn(ShaderProgress<'_>) + Sync)) -> Result<(), String> {
	if shaders::is_installed() {
		return Ok(());
	}
	let library = engine_shader_cache()?.prepare(formats, progress)?;
	shaders::install(library);
	Ok(())
}

/// The engine shaders for `formats` as pak entries (`engine://shaders/<name>.<format>.mshader`), for packed games.
pub fn engine_shader_pak_entries(formats: &[ShaderFormat]) -> Result<Vec<(String, Vec<u8>)>, String> {
	let library = engine_shader_cache()?.prepare(formats, &|_| {})?;
	let mut entries = Vec::new();
	for &format in formats {
		for &name in shaders::programs() {
			let code = library.get(name, format).ok_or_else(|| format!("engine shader `{name}` has no {format:?} code"))?;
			entries.push((shaders::pak_path(name, format), shaders::to_file(code, format)));
		}
	}
	Ok(entries)
}

/// Makes the engine shaders for `format` available before the renderer starts: already installed (Studio's splash,
/// embedded), from the game's pak, or compiled through the user cache.
pub(crate) fn ensure_engine_shaders(assets: &AssetManager, format: ShaderFormat) -> Result<(), String> {
	if shaders::is_installed() {
		return Ok(());
	}
	let source = assets.source();
	if shaders::programs().iter().any(|name| source.exists(&shaders::pak_path(name, format))) {
		let mut library = ShaderLibrary::new();
		for &name in shaders::programs() {
			let path = shaders::pak_path(name, format);
			let code = source.read(&path).map_err(|e| format!("the game's pak has no engine shader '{path}': {e}"))?;
			library.insert(name, format, shaders::from_file(&code, format).map_err(|e| format!("'{path}' in the game's pak: {e}"))?);
		}
		shaders::install(library);
		return Ok(());
	}
	let compiled = std::sync::atomic::AtomicUsize::new(0);
	prepare_engine_shaders(&[format], &|p| {
		if p.compiled {
			compiled.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
		}
	})
	.map_err(|e| format!("engine shaders: {e}"))?;
	let compiled = compiled.into_inner();
	if compiled > 0 {
		mochi_log!("Compiled {compiled} engine shader(s) into the shader cache");
	}
	Ok(())
}
