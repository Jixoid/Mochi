# Architecture

> **Stability:** Stable for the layering and data flow, Evolving for the per-crate details.

Mochi is a Cargo workspace. Every crate lives in [`crates/`](../../crates); the root crate `mochi`
([`src/lib.rs`](../../src/lib.rs)) only re-exports them (`mochi::rhi`, `mochi::rendering`, ...).

## Layers

```
 App        mochi_cli   mochi_studio   mochi_runtime         mochi_nimbus   mochi_plugin
               \            |             /
 Core                   mochi_core  ── picks concrete backends behind features
                            |
 Engine     mochi_asset  mochi_rendering  mochi_scene  mochi_script  mochi_audio
            mochi_nav    mochi_material   mochi_input  mochi_display
                            |
 Data                   mochi_files
                            |
 Abstraction   mochi_rhi            mochi_phi              mochi_ahi
 Backends      _vulkan, _directx    _baryon, _jolt,        _cpal
                                    _physx, _dummy
                            |
 Foundation           mochi_except   mochi_math
```

Lower layers never depend on higher ones. Run `cargo tree -p <crate> -e normal` to see one crate's real dependencies.

### Rules

1. **Engine crates use the abstractions, never a backend.** `mochi_rendering` talks to `mochi_rhi` traits, the scene to
   `mochi_phi`, audio to `mochi_ahi`. Only `mochi_core` names concrete backends, each behind a feature
   (see [Building](building.md#backend-features)). Backend crates may use each other as dev-dependencies for tests.
2. **`mochi_files` is the only place that defines file formats.** Readers and writers of `.mscene`, `.masset`, ... go
   through it. Source-side (RON/glTF) code sits behind its `raw` feature, so the runtime does not ship it.
3. **`mochi_math` has no external math library.** Vectors, matrices, quaternions and transforms are Mochi's own types.
4. **Logging goes through `mochi_except`** (`mochi_log!`, `mochi_warn!`, `mochi_error!`, `mochi_panic!`, ...), not
   `println!`. Only CLI and self-test output print directly.

## Crates

| Crate | Role |
|---|---|
| `mochi_except` | Logging, errors, panic handling |
| `mochi_math` | Vector, matrix, quaternion and transform types |
| `mochi_rhi` | Rendering hardware interface: device, resources, pipelines, command recording |
| `mochi_rhi_vulkan`, `mochi_rhi_directx` | RHI backends (ash + gpu-allocator; DirectX 12 on Windows) |
| `mochi_phi` | Physics interface: world, bodies, colliders, joints, ray casts |
| `mochi_phi_baryon`, `_jolt`, `_physx`, `_dummy` | Physics backends; Baryon is the pure-Rust default |
| `mochi_ahi` | Audio hardware interface: output device and stream |
| `mochi_ahi_cpal` | Audio backend on `cpal` |
| `mochi_files` | File formats: cooked binaries and, behind `raw`, their RON/glTF sources; texture compression behind `compress` |
| `mochi_material` | Material templates, instances, textures |
| `mochi_scene` | ECS scene (on `hecs`): components, meshes, animation, IK, particles, tweens, character controller, navigation and audio components |
| `mochi_nav` | Navmesh baking and queries (Recast/Detour) |
| `mochi_rendering` | The renderer: render passes, post-processing, HUD, GPU profiler |
| `mochi_audio` | Mixer, buses, effects, spatial audio on top of `mochi_ahi` |
| `mochi_script` | QW script loading and the API scripts call (`mochi.qw` + `api.rs`) |
| `mochi_input` | Keyboard, mouse and touch state from `winit` events |
| `mochi_display` | Window, surface and swapchain |
| `mochi_asset` | Asset manager, virtual file system, directory and `.mpak` sources |
| `mochi_core` | The engine: config, backend selection, frame loop, runners for desktop and Android |
| `mochi_cli` | The `mochi` binary |
| `mochi_runtime` | `cdylib` that runs exported games (Android) |
| `mochi_studio` | The editor (`mochi-studio`); UI layouts in `design/*.qdl` |
| `mochi_nimbus` | Editor widgets on top of the Nimbus UI library |
| `mochi_plugin` | Loading native plugins |
| `mochi_self_test` | The `cargo self-test` gate |

## From project files to a running game

```
 project/                         mochi compile               project/target/
   *.masset.ron  + .glb/.png  ──►  cook (mochi_files, raw)  ──►  *.masset   (meshes, materials, BC7/ASTC textures)
   *.mscene.ron                                             ──►  *.mscene   (+ *.mnav when the scene has navigation)
   *.mprefab.ron, *.manimgraph.ron                          ──►  *.mprefab, *.manimgraph
   *.qw (scripts)                 qw compiler               ──►  native shared library per script
                                                                       │
                                              mochi pack ──►  game.mpak (one archive)
                                                                       │
                            AssetManager (mochi_asset): DirSource (target/) or PakSource (.mpak)
                                                                       │
                                                  Scene (hecs world) + RenderingSystem
```

- `mochi compile` (in [`crates/mochi_cli/src/compile.rs`](../../crates/mochi_cli/src/compile.rs)) finds sources by
  extension, skips files whose output is newer, and runs the jobs in parallel. The output path is the source path
  without `.ron`.
- `.qw` files under the project's top-level `shaders/` folder are shaders, not scripts. They (and `.mshader.ron` node
  graphs) are compiled to SPIR-V and DXIL while cooking the `.masset` that uses them
  ([`crates/mochi_files/src/masset_raw/mod.rs`](../../crates/mochi_files/src/masset_raw/mod.rs)).
- Assets are addressed through the VFS ([`crates/mochi_asset/src/vfs.rs`](../../crates/mochi_asset/src/vfs.rs)) with
  three mounts: `res://` (project), `engine://` (built-in assets) and `user://` (settings and caches).

## Scripts

A QW script compiles to a native shared library. The engine loads it with `libloading`, asks for the size and alignment
of its state struct, allocates one state per entity, and calls the exported hooks (`on_start`, `on_update`,
`on_fixed_update`, collision and trigger hooks, ...). See
[`crates/mochi_script/src/qw.rs`](../../crates/mochi_script/src/qw.rs).

In the other direction, scripts call the engine through the `MochiEngine` iface in
[`mochi.qw`](../../crates/mochi_script/src/mochi.qw). After loading a script, the engine passes a static VMT for it
to the script's `mochi_bind` export ([`engine_vmt.rs`](../../crates/mochi_script/src/engine_vmt.rs)); each VMT entry
forwards to a function in [`api.rs`](../../crates/mochi_script/src/api.rs). The script library therefore imports no
symbols from the host, which a Windows DLL could not do, and the same library works under the CLI, Studio, tests and
exported games. The method order of the iface is the ABI: it must match `engine_vmt!`, which a unit test checks. While a hook runs, the scene, physics and input are reachable through a
thread-local script context. Calls that affect engine systems outside the scene (post-processing, scene loading,
prefab spawning, audio, AA mode, ...) are queued as requests; the frame loop drains the queues after the scripts run.

## The frame

`Engine::step_simulation` in [`crates/mochi_core/src/engine.rs`](../../crates/mochi_core/src/engine.rs) runs one frame.
In order:

1. **Time:** apply hit-stop and the script time scale.
2. **Fixed steps:** while the accumulator holds a whole fixed timestep: scripts' `on_fixed_update`, one physics step,
   then collision and trigger events to scripts.
3. **Scripts:** `on_update`.
4. **Scene systems:** navigation (agents, obstacles), tweens, animation, particles.
5. **Script requests:** sounds and music, cursor capture, exit, AA and frame generation, post-processing changes, scene
   operations (spawn prefab, load scene), audio bus changes.

Rendering happens after this, in `render_to_display` (game window) or `render_to_target` (Studio viewport).

The same `Engine` type runs the game (`mochi debug`, `mochi run`), exported builds (`mochi_runtime`) and the Studio
viewport. `StepOptions` turns systems on or off per frame: the editor preview (`StepOptions::editor_preview`) only runs
particles, and leaves physics, scripts, animation and audio off.
