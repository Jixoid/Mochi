# Building

> **Stability:** Evolving

## Toolchain

Mochi builds on a pinned **nightly** Rust (edition 2024). The exact version is in
[`rust-toolchain.toml`](../../rust-toolchain.toml); rustup installs it the first time you run `cargo` in the repository.
Clippy and rustfmt come with it.

## External tools

| Tool | Needed for |
|---|---|
| `cmake` and a C++ compiler (`clang++` or `g++`) | The Jolt and PhysX backends, which a plain `cargo build` compiles |
| ALSA headers (`libasound2-dev` on Debian/Ubuntu) and `pkg-config` | The `cpal` audio backend on Linux |
| udev headers (`libudev-dev` on Debian/Ubuntu) | Gamepads on Linux |
| Vulkan driver | Running anything that renders |
| [QW compiler](https://github.com/Jixoid/QW) and LLVM's `ld.lld` | Compiling `.qw` scripts at runtime and rebuilding engine shaders |
| `spirv-val` (optional) | Extra SPIR-V validation in `cargo self-test` |
| `cargo-deny`, `cargo-audit` | `cargo self-test` |
| `cargo-ndk` + Android SDK/NDK (optional) | the export template for Android |
| `cargo-xwin` (optional) | the export template for Windows on Linux |

Setting up QW is described in [Getting started](../game/getting-started.md#setting-up-qw).

## Commands

```bash
cargo build                         # whole workspace
cargo build -p mochi_rendering      # one crate (faster for local changes)
cargo run -p mochi_cli -- debug examples/physics_test
cargo run -p mochi_studio
cargo test -p mochi_math            # one crate's tests
cargo self-test                     # the full pre-commit / CI gate
```

`cargo self-test` is an alias defined in [`.cargo/config.toml`](../../.cargo/config.toml). See
[Self-test & CI](self-test-and-ci.md).

## Backend features

Engine crates only depend on the abstraction crates (`mochi_rhi`, `mochi_phi`, `mochi_ahi`). Concrete backends are
pulled in by [`mochi_core`](../../crates/mochi_core/Cargo.toml) behind features:

| Feature | Backend crate | Backend id |
|---|---|---|
| `rhi_vulkan` | `mochi_rhi_vulkan` | `vulkan` |
| `rhi_directx` | `mochi_rhi_directx` (Windows only) | `directx` |
| `phi_baryon` | `mochi_phi_baryon` (pure Rust) | `baryon` |
| `phi_jolt` | `mochi_phi_jolt` | `jolt` |
| `phi_physx` | `mochi_phi_physx` | `physx` |
| `ahi_cpal` | `mochi_ahi_cpal` | `cpal` |

The root crate `mochi` ([`Cargo.toml`](../../Cargo.toml)) turns all of them on, and the CLI, Studio and runtime depend on
it, so a normal build contains every backend.

At startup a backend is chosen by id: a command-line flag (`--backend-rhi`, `--backend-phi`, `--backend-ahi`) wins over
the `rhi`/`phi`/`ahi` fields in `mochi.ron`. An unknown id logs a warning and falls back to the first backend compiled
in, in the order of the table above. The code is in
[`crates/mochi_core/src/backends.rs`](../../crates/mochi_core/src/backends.rs).

## Other features

| Crate | Feature | What it adds |
|---|---|---|
| `mochi_files` | `raw` | The source-side formats (RON, glTF, images) used to cook assets |
| `mochi_files` | `compress` | BC7/ASTC texture compression (implies `raw`) |
| `mochi_cli`, `mochi_studio` | `compress` (default) | Pass-through to `mochi_files/compress` |
| `mochi_core` | `dev_hooks` | Development overrides read from the environment: the `MOCHI_TEST_*` switches and frame capture ([self-test page](self-test-and-ci.md#automated-runs-and-frame-captures)), `MOCHI_PROFILE=1` (per-second frame budget and per-pass GPU times in the log) and `MOCHI_FORCE_VK11_FALLBACK=1` (Vulkan 1.1 code paths) |
| `mochi` (root) | `dev_hooks` (default) | Pass-through to `mochi_core/dev_hooks` |

The engine at runtime only needs the cooked binary formats, so `mochi_runtime` builds without `raw`. Without
`dev_hooks` a game ignores the override variables, so players cannot switch them on; exported games are meant to be
built with `--no-default-features`.

## Engine shaders

Built-in shaders live in [`res/shaders/`](../../res/shaders) as QW sources only (one file per feature with named entry points, shared code in
`lib/`); no compiled shader is committed. The `mochi_rendering` build script embeds the sources, and the engine compiles
them when it starts ([`shader_cache.rs`](../../crates/mochi_rendering/src/shader_cache.rs)):

- **Studio** compiles them behind its splash screen, for every RHI backend of the build.
- **`mochi debug`** compiles the ones it needs when the engine starts.
- **Packed games** never compile: `mochi pack` and `mochi export` put the compiled shaders into the pak under
  `engine://shaders/`, and the engine loads them from there.

Compiled shaders go to the user cache (`~/.cache/mochi/shaders/<spv|dxil>/` on Linux, `%LOCALAPPDATA%\Mochi\cache\shaders`
on Windows). A file is reused while its sources hash the same, so editing a shader recompiles only that shader, or every
shader after a change in `lib/`; a new QW version clears the cache. With a warm cache, Studio also starts without QW.
Mochi finds QW's libraries next to the `qw` binary when the `QW_*` variables do not name existing folders.

`lib/` is also the shader library of projects: the `mochi_files` build script embeds it, and the asset pipeline
compiles it once for each shader target to a QW unit (`.qwu`, kept in the project's `target/shader_library/`). Project
shaders that use `mochi::` are compiled against that unit ([`qw.rs`](../../crates/mochi_files/src/qw.rs)).
`lib/mesh.qw` is the surface shader contract ([Surface shaders](../game/surface-shaders.md)): change it together with `ObjectPushConstants`
([`system/mod.rs`](../../crates/mochi_rendering/src/system/mod.rs)) and `PbrProperties`
([`types.rs`](../../crates/mochi_material/src/types.rs)).

Studio on Android cannot run QW, so its APK is built with the `embed_shaders` feature, which compiles the shaders
into the binary at build time. `cargo self-test` compiles every shader for SPIR-V and DXIL.

## Pipeline cache

Driver-compiled pipelines (PSOs) are kept in the user cache as `pso/<key>.bin`, where the key names the backend, GPU
and driver (`Device::pipeline_cache_key`). Studio and `mochi debug` share the `Mochi` folder; a packed game uses
its own folder, named after the project. The file is loaded when the device is created and saved when it grows
(checked every 600 frames and on exit), never above 64 MiB ([`pso_cache.rs`](../../crates/mochi_core/src/pso_cache.rs)).
A blob from another GPU or driver is ignored. The file only fits this machine, so it never goes into a project or pak;
deleting it only costs pipeline compile time. Vulkan keeps a cache; DirectX 12 does not yet, because its drivers
already cache pipelines themselves. On Android a game has no user cache folder yet, so it has no PSO cache.

## Cross-compiling

- **Android:** `rustup target add aarch64-linux-android`, install `cargo-ndk` and the Android SDK/NDK (`ANDROID_HOME`,
  `ANDROID_NDK_HOME`).
- **Windows:** build natively on Windows; CI covers it (see [Self-test & CI](self-test-and-ci.md)). On Linux,
  [`cargo-xwin`](https://github.com/rust-cross/cargo-xwin) builds `mochi-game.exe` for exports.

## Export templates

`mochi export` puts an engine that is already built next to the game
([`templates.rs`](../../crates/mochi_cli/src/templates.rs)). The [release workflow](../../.github/workflows/release.yml)
adds one `mochi-<tag>-template-<target>.zip` per target and one with the Adreno driver, and the tool downloads the one
of its own version.

A `mochi` that runs from its source code compares the engine with the release tag (`git diff`). If something differs,
it builds the template with Cargo: `cargo-ndk` for Android, `cargo-xwin` for Windows on Linux. Crates that no game has
(Studio, the Hub, the server, ...; `TOOL_CRATES`) do not count. Linux templates cannot be built on Windows; give one
with `--template`.

The Adreno driver is compared by its own folder, so a changed engine still downloads it. After a change in that folder,
run the [driver script](../../packaging/android/adreno-driver/build.sh) by hand.

## Packaging

Platform installers and packaging scripts live in [`packaging/`](../../packaging):

- **Windows installer:** [`packaging/windows/mochi.iss`](../../packaging/windows/mochi.iss) (Inno Setup 6; built
  automatically in release CI or locally with `iscc packaging\windows\mochi.iss`).
- **Arch Linux (AUR):** [`packaging/arch/mochi-bin/PKGBUILD`](../../packaging/arch/mochi-bin/PKGBUILD).
- **Linux service:** [`packaging/linux/mochi-server.service`](../../packaging/linux/mochi-server.service), a systemd
  unit for `mochi-server`, shipped in the release archive and installed by the Arch package.
- **Android Studio APK:** [`packaging/android/build_apk.sh`](../../packaging/android/build_apk.sh). The APK has two
  activities ([`AndroidManifest.xml`](../../packaging/android/AndroidManifest.xml)): the Hub (`libmochi_hub.so`, the
  launcher entry) and the editor (`libmochi_studio.so`, in its own process), which the Hub starts with intent extras.
  It brings the Turnip driver for Adreno GPUs; see [Adreno driver notes](adreno.md#the-driver-in-the-game) for what building
  that needs.
- **Linux desktop entries:** [`org.qaos.mochi.hub.desktop`](../../crates/mochi_hub/linux/org.qaos.mochi.hub.desktop)
  (the Hub) and [`org.qaos.mochi.studio.desktop`](../../crates/mochi_studio/linux/org.qaos.mochi.studio.desktop)
  (opens scene files in the editor).
