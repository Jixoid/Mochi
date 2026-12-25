# Architecture

> **Stability:** Stable for the layering and data flow, Evolving for the per-crate details.

Mochi is a Cargo workspace. Every crate lives in [`crates/`](../../crates); the root crate `mochi`
([`src/lib.rs`](../../src/lib.rs)) only re-exports them (`mochi::rhi`, `mochi::rendering`, ...).

## Layers

```
 App        mochi_cli   mochi_studio   mochi_runtime         mochi_nimbus   mochi_plugin
            mochi_hub   mochi_server  mochi_editor  mochi_mcp
               \            |             /
 Core                   mochi_core  ── picks concrete backends behind features
                            |
 Engine     mochi_project  mochi_asset  mochi_script  mochi_rendering  mochi_nav  mochi_audio
            mochi_physics  mochi_animation  mochi_material  mochi_input  mochi_display
                            |
 Data                   mochi_files
                            |
 Abstraction   mochi_rhi            mochi_phi              mochi_ahi
 Backends      _vulkan, _directx    _baryon, _jolt,        _cpal
                                    _physx
                            |
 ECS                 mochi_ecs  mochi_reflect (+ _derive)
                            |
 Foundation           mochi_except   mochi_math
```

Lower layers never depend on higher ones; `cargo self-test` checks this ([stage 1](self-test-and-ci.md)). Run
`cargo tree -p <crate> -e normal` to see one crate's real dependencies.

### Rules

1. **Engine crates use the abstractions, never a backend.** `mochi_rendering` talks to `mochi_rhi` traits, `mochi_physics` to
   `mochi_phi`, audio to `mochi_ahi`. Only `mochi_core` names concrete backends, each behind a feature
   (see [Building](building.md#backend-features)). Backend crates may use each other as dev-dependencies for tests.
2. **`mochi_files` is the only place that defines file formats.** Readers and writers of `.mscene`, `.mmesh`, ... go
   through it. Source-side (RON/glTF) code sits behind its `raw` feature, so the runtime does not ship it.
3. **`mochi_math` has no external math library.** Vectors, matrices, quaternions and transforms are Mochi's own types.
4. **Logging goes through `mochi_except`** (`mochi_log!`, `mochi_warn!`, `mochi_error!`, `mochi_panic!`, ...), not
   `println!`. Only CLI and self-test output print directly.
5. **A crate's API is what its `lib.rs` exports.** Keep modules private (`mod x;`) and re-export the public types by
   name (`pub use x::{A, B};`); everything else is `pub(crate)` or private. The workspace enables `unreachable_pub`
   ([`Cargo.toml`](../../Cargo.toml)), and every crate inherits it with `[lints] workspace = true`. Plain data
   (components, settings, descriptors) may have `pub` fields; types that guard state (systems, managers, GPU
   resources) keep their fields private and expose methods.
6. **Components belong to the crate of the feature they serve,** not to a shared scene crate, and are declared with
   `#[derive(Component)]` (see [Entities and components](#entities-and-components)).

## Crates

| Crate | Role |
|---|---|
| `mochi_except` | Logging, errors, panic handling |
| `mochi_math` | Vector, matrix, quaternion and transform types |
| `mochi_reflect`, `mochi_reflect_derive` | Runtime reflection: `Reflect`, `TypeInfo`, `Value`, `#[derive(Reflect)]` |
| `mochi_ecs` | `Component` trait, `#[derive(Component)]`, `ComponentRegistry`, transforms, hierarchy, `Name`/`Tag`, `EntityId` (on `hecs`) |
| `mochi_rhi` | Rendering hardware interface: device, resources, pipelines, command recording |
| `mochi_rhi_vulkan`, `mochi_rhi_directx` | RHI backends (ash + gpu-allocator; DirectX 12 on Windows) |
| `mochi_phi` | Physics interface: world, bodies, colliders, joints, ray casts |
| `mochi_phi_baryon`, `_jolt`, `_physx` | Physics backends; Baryon is the pure-Rust default |
| `mochi_ahi` | Audio hardware interface: output device and stream |
| `mochi_ahi_cpal` | Audio backend on `cpal` |
| `mochi_files` | File formats: cooked binaries and, behind `raw`, their RON/glTF sources; texture compression behind `compress` |
| `mochi_material` | Material templates, instances, textures |
| `mochi_animation` | Skeletal animation: rigs, clips, clip player, animation graphs (`Animator`), IK, the `Skeleton` pose; timelines over any component (`TimelinePlayer`) |
| `mochi_physics` | Physics components (`RigidBody`, shape colliders, joints, `CharacterController`) and `Physics`, which keeps a `mochi_phi` world in step with them |
| `mochi_nav` | Navmesh baking and queries (Recast/Detour); nav agent, obstacle and off-mesh link components and the `Navigation` resource |
| `mochi_rendering` | The renderer: render passes, post-processing, HUD, GPU profiler; mesh, sprite, camera, light and particle components and the environment settings |
| `mochi_audio` | Mixer, buses, effects, spatial audio on top of `mochi_ahi`; audio source and listener components |
| `mochi_script` | QW script loading and the API scripts call (`mochi.qw` + `api.rs`); tweens and `ScriptVars` |
| `mochi_input` | Keyboard, mouse, touch and gamepad state, and the named actions they drive |
| `mochi_display` | Window, surface and swapchain |
| `mochi_asset` | Asset manager, virtual file system, directory and `.mpak` sources |
| `mochi_project` | The project file (`mochi.ron`) and `UserDirs`, the per-user config, data, state and cache folders of each platform |
| `mochi_core` | The engine: backend selection, frame loop, runners for desktop and Android |
| `mochi_cli` | The `mochi` binary |
| `mochi_runtime` | Runs exported games: a `cdylib` on Android, `mochi-game` on desktops |
| `mochi_studio` | The editor (`mochi-studio`); UI layouts in `design/*.qdl`. Started without a project, scene or server, it starts the Hub |
| `mochi_hub` | Mochi Hub (`mochi-hub`): recent and new projects, saved servers. It starts the editor as another process (on Android, another activity with intent extras) and does not depend on `mochi_studio` |
| `mochi_paint` | Drawing on images and tilemaps without a UI, shared by Studio and the MCP tools |
| `mochi_editor` | Editing scenes without a UI: scene documents with prefab views, ops and transactions, per-user history, component locks, actors |
| `mochi_server` | The session host (projects, open scenes, sessions, broadcast), its wire protocol and TCP listener, Studio's link and scene copy, the MCP tools, and the `mochi-server` binary |
| `mochi_mcp` | Model Context Protocol (JSON-RPC lines) for any backend, connection files of local Studios, and the stdio bridge behind `mochi mcp` |
| `mochi_nimbus` | Widgets on top of the Nimbus UI library, the window icon and theme of Studio and the Hub, and Android activity helpers |
| `mochi_plugin` | Loading native plugins |
| `mochi_self_test` | The `cargo self-test` gate |

## Entities and components

The world is a [`hecs`](https://docs.rs/hecs) world; [`mochi_ecs`](../../crates/mochi_ecs/src/lib.rs) adds what the
engine needs on top of it.

**Components.** A component that scenes store and the editor shows derives `Component`:

```rust
#[derive(Component, Clone, Debug, Default)]
#[component(name = "Health")] // stable name in scene files; defaults to the type name
pub struct Health {
	/// Shown as the field's tooltip in Studio.
	#[reflect(range(0.0, 1000.0))]
	pub max: f32,
	#[reflect(skip)] // runtime state: not saved, not shown
	pub regen_timer: f32,
}
```

The derive also implements `Reflect` ([`mochi_reflect`](../../crates/mochi_reflect/src/lib.rs)): the type describes
its fields (`TypeInfo`, with editor hints from `#[reflect(...)]`: `range`, `step`, `label`, `color`, `hidden`, `skip`,
and `asset = "ext"` for project file paths) and converts to and from a dynamic `Value`. A struct value may name only
some fields, so a single field can be changed by path (`set_path(&mut c, "material.friction", v)`); fields a value does
not know are ignored. The supported field types are in [`impls.rs`](../../crates/mochi_reflect/src/impls.rs); nested
structs and enums (unit variants and variants with named fields) derive `Reflect`. `Value` has a text form (a RON
subset, [`text.rs`](../../crates/mochi_reflect/src/text.rs)) and a compact binary form
([`binary.rs`](../../crates/mochi_reflect/src/binary.rs)).

Each crate registers its components in a `ComponentRegistry` from a `register(&mut ComponentRegistry)` function
(see `mochi_ecs::register`); [`mochi_asset::engine_components`](../../crates/mochi_asset/src/components.rs) collects
them all. The registry reads, applies, inserts and removes components by name on any entity, without knowing their
types; this is what Studio's inspector and the scene format are built on. Backend handles and other runtime-only state
are not components: keep them in plain structs the owning system inserts. When a component needs GPU resources or
loaded files, it stores only what a user picks (a path, a flag) and the loader builds the runtime part next to it:
`Model` (a `mesh` file or shape plus per-slot `materials`) becomes `MeshRenderer`s, `Animator` becomes `AnimatorState`s (see
[`AssetManager::resolve`](../../crates/mochi_asset/src/manager.rs)).

**Scene and prefab files.** A scene (`.mscene.ron`) or prefab (`.mprefab.ron`) is a
[`Document`](../../crates/mochi_files/src/document.rs): a tree of entities, each with an optional `id` (an `EntityId`),
an optional `prefab` path and a map from component name to value. Nothing is special-cased: the transform, the name and
scene settings are components like any other, and a value lists only what differs from the component's default. The
cooked `.mscene`/`.mprefab` is the same document in the binary `Value` form. `mochi compile` checks every component
name, value and asset path against the registry. A component marked `#[component(scene_setting)]` is a scene setting:
it may only be on the scene's single `Environment` entity (never in a prefab or instance), and
[`environment::<T>()`](../../crates/mochi_ecs/src/environment.rs) reads it from there alone. An entity with `prefab` is an instance:
[`mochi_files::prefab::instantiate`](../../crates/mochi_files/src/prefab.rs) turns it into the prefab's entity tree with
the instance's components, `overrides` (changes to prefab entities by their id in the prefab) and `removed` entities
applied, and the instance's children appended. Prefab entities get ids derived from the instance's id, so they are the
same on every load and references inside the prefab follow them. The loader spawns that tree and Studio shows and edits
it, so both read instances the same way; Studio writes an edit of a prefab entity as an override holding only the fields
that differ from the prefab ([`crates/mochi_editor/src/tx.rs`](../../crates/mochi_editor/src/tx.rs)).

**Transforms.** An entity has two transforms:

- `LocalTransform` (saved as `Transform`) is its translation, rotation and scale relative to its parent, or to the
  world when it has no parent. Scenes store it; scripts, physics sync and the editor write it.
- `WorldTransform` is the resulting world matrix: the local transform multiplied by every ancestor's.
  `propagate_transforms` recomputes it each frame, so rendering, audio and physics read one matrix instead of walking
  the hierarchy. It is derived data: it is never saved, and writes to it are lost on the next propagation.

**Scene.** `mochi_ecs::Scene` is the world plus its resources: one value per type for scene-wide state that belongs to
a feature crate, such as `mochi_nav::Navigation` (navmesh and crowd) or `mochi_script::TweenSystem`. Each crate updates
its own part through a function (`mochi_animation::update_animations`, `mochi_nav::update_navigation`, ...), called in
order by the frame loop. Scene-wide settings that should be saved, like post-processing, sky, fog and ambient light,
are components on the entity marked with `Environment` instead (`PostProcess`, `Sky`, `Fog`, `AmbientLight`,
`Physics` for gravity, `Navigation` for navmesh baking); `mochi_ecs::environment` and `environment_mut` reach them.

**Physics.** Physics is described only by components; [`mochi_physics::Physics`](../../crates/mochi_physics/src/physics.rs)
owns the backend world and the entity ↔ body/collider/joint maps. `Physics::sync` runs before every step: it creates
what is new, rebuilds what changed, removes what is gone (so despawning an entity is enough) and moves bodies whose
entity was moved. `Physics::write_back` copies dynamic bodies into their `LocalTransform`, relative to the parent.
A collider belongs to the `RigidBody` on its entity or the nearest ancestor, so children add shapes to a compound body;
a collider with no body above it gets an implicit static body. Joints name their target by `EntityId`. Scale is not
applied to physics shapes.

**Hierarchy.** `Parent` and `Children` are kept in sync by `set_parent`, `remove_parent` and `despawn_recursive`; they
cannot be built by hand. **`EntityId`** is a stable 64-bit id that survives save and load, unlike `hecs::Entity`, for
references between entities in files.

## From project files to a running game

```
 project/                         mochi compile               project/target/
   .glb/.gltf, images, *.qw shaders  cook (mochi_files, raw) ──►  *.mmesh, *.mtexture (BC7/ASTC), *.mshader
   *.mmaterial.ron, *.mshader.ron                           ──►  *.mmaterial, *.mshader
   *.mscene.ron                                             ──►  *.mscene   (+ *.mnav when the scene has navigation)
   *.mprefab.ron, *.manimgraph.ron                          ──►  *.mprefab, *.manimgraph
   *.msprite.ron, *.mtilemap.ron, *.mtimeline.ron           ──►  *.msprite, *.mtilemap, *.mtimeline
   *.qw (scripts)                 qw compiler               ──►  native shared library per script
                                                                       │
                                              mochi pack ──►  game.mpak (one archive)
                                                                       │
                            AssetManager (mochi_asset): DirSource (target/) or PakSource (.mpak)
                                                                       │
                                                  Scene (hecs world) + RenderingSystem
```

- `mochi compile` (in [`crates/mochi_cli/src/compile.rs`](../../crates/mochi_cli/src/compile.rs)) finds sources by
  extension, cooks the files that scenes and prefabs reference, skips outputs newer than their source (and sidecar),
  and runs the jobs in parallel.
- **Assets are the files themselves.** A component names a project file (`models/duck.glb`, `textures/smoke.png`,
  `materials/gold.mmaterial.ron`); `cooked_path` in
  [`crates/mochi_files/src/asset_path.rs`](../../crates/mochi_files/src/asset_path.rs) maps it to its output (`.ron`
  dropped, otherwise `.mmesh`/`.mtexture`/`.mshader` appended). Import settings (scale, forward axis, mipmaps, ...)
  live in an optional sidecar `<file>.meta.ron`
  ([`ImportSettings`](../../crates/mochi_files/src/import/mod.rs)). A glTF file also produces sub-assets, addressed with
  a label: `models/x.glb#material0` and `#image3` cook to `models/x.glb.material0.mmaterial` and so on.
- A `.qw` file in a `shaders/` folder is shader code. Its entry points have any names, and their attributes give the
  stages; a reference picks one with a label (`shaders/cloth.qw#silk`). QW code and `.mshader.ron` node graphs are
  compiled to SPIR-V and DXIL ([`crates/mochi_files/src/import/shader.rs`](../../crates/mochi_files/src/import/shader.rs)).
  Other `.qw` files are scripts.
- Textures are cooked without a colorspace; the loader picks an sRGB or linear view by use (base color and emissive
  are sRGB, normal, ORM and HDRI are linear).
- Assets are addressed through the VFS ([`crates/mochi_asset/src/vfs.rs`](../../crates/mochi_asset/src/vfs.rs)) with
  three mounts: `res://` (project), `engine://` (built-in assets) and `user://` (settings and caches).

## Scripts

A QW script compiles to a native shared library. The engine loads it with `libloading` and calls its `mochi_script`
export with a `Slot`. `Slot::fill` writes there the size and alignment of the state struct and one function for each
method of the `Script` trait, and the first state where the engine made room for it: one for each entity. See
[`crates/mochi_script/src/qw.rs`](../../crates/mochi_script/src/qw.rs).

In the other direction, scripts call the engine through the `Engine` trait in
[`mochi.qw`](../../crates/mochi_script/src/mochi.qw). After loading a script, the engine passes a static VMT for it
to the script's `mochi_bind` export ([`engine_vmt.rs`](../../crates/mochi_script/src/engine_vmt.rs)); each VMT entry
forwards to a function in [`api.rs`](../../crates/mochi_script/src/api.rs). The script library therefore imports no
symbols from the host, which a Windows DLL could not do, and the same library works under the CLI, Studio, tests and
exported games. The method order of the trait is the ABI: it must match `engine_vmt!`, which a unit test
checks. While a hook runs, the scene, physics and input are reachable through a thread-local script context. Calls that affect engine systems outside the scene (post-processing, scene loading,
prefab spawning, audio, AA mode, ...) become `EngineCommand`s in the script system's
[`EngineLink`](../../crates/mochi_script/src/link.rs), and values scripts read back (time scale, cursor capture, AA mode,
bus volumes, screen size) come from its `EngineStatus`. Each engine has its own link, so a game and the Studio viewport
in one process never see each other's requests.

## The frame

`Engine::step_simulation` in [`crates/mochi_core/src/engine.rs`](../../crates/mochi_core/src/engine.rs) applies hit-stop
and the script time scale, then runs the engine's [`Schedule`](../../crates/mochi_ecs/src/schedule.rs): named systems
in the stages `First`, `FixedUpdate` (once per elapsed fixed timestep), `Update`, `PostUpdate` and `Last`. A system is a
function of a [`Frame`](../../crates/mochi_core/src/systems.rs), which borrows the scene, physics, scripts, assets,
rendering and audio for the frame. The default systems, in order:

1. **FixedUpdate:** `scripts.fixed_update`, `physics.step`, `scripts.physics_events` (collision and trigger hooks).
2. **Update:** `physics.write_back`, `scripts.update`, `navigation`, `tweens`, `animation`, `particles`.
3. **PostUpdate:** `engine.commands` (the scripts' `EngineCommand`s, in the order they were made), `audio`.

`Engine::schedule_mut` adds, reorders (`Order::Before`/`After` a named system), disables or removes systems.
Rendering happens after this, in `render_to_display` (game window) or `render_to_target` (Studio viewport).

The same `Engine` type runs the game (`mochi debug`, `mochi run`), exported builds (`mochi_runtime`) and the Studio
viewport. `StepOptions` turns systems on or off per frame: the editor preview (`StepOptions::editor_preview`) only runs
particles, and leaves physics, scripts, animation and audio off.

## Rendering

[`RenderingSystem`](../../crates/mochi_rendering/src/system/mod.rs) draws a frame as a render graph
([`mochi_rendering::graph`](../../crates/mochi_rendering/src/graph/mod.rs)). The game window and the Studio viewport
build the same graph in [`frame_graph.rs`](../../crates/mochi_rendering/src/system/frame_graph.rs); only the output
target differs. Each pass names the textures it reads and writes, and the graph:

- runs the passes in the order they were added, skipping those whose output nothing reads;
- creates the frame's transient textures, keeping them for later frames (one set per frame in flight) and letting
  textures that are never needed at the same time share memory;
- keeps history textures (TAA, FSR, temporal SMAA) from frame to frame, recreating them when their size or format
  changes;
- resolves every texture before the passes run, so their bindless ids can go into the scene buffer.

Subsystems (shadows, post-processing, anti-aliasing and the others) keep their pipelines and settings; the textures
they draw into belong to the graph. Shadow maps and baked environment maps stay with their subsystems, because they
are reused across frames. The GPU profiler times every pass that ran, by name. Frame generation's second present, which
shows the real frame after the generated one, runs outside the graph.

Before the frame's own image, [`views.rs`](../../crates/mochi_rendering/src/system/views.rs) draws the
[sub viewports](../game/sub-viewports.md) that are due, with the same graph and into the same command buffer. What
changes from view to view exists once per view: the buffers that the CPU writes (`FRAME_SLOTS`), the history textures
(their keys start with the name of the view), the last frame's matrices and the exposure. What belongs to the scene
happens once per frame, for the frame's own image: moving particles, updating the grids of the global illumination.
Nodes run for every view.

Engine code and plugins add passes with `RenderingSystem::add_node(stage, node)`. A
[`RenderNode`](../../crates/mochi_rendering/src/system/nodes.rs) is called every frame with the image at its
`NodeStage` and returns the image later passes use. It can create textures and history textures, add passes, and read
the scene, depth and velocity:

| Stage | Image | Position in the frame |
|---|---|---|
| `Scene` | HDR scene color, render resolution | after the forward pass, sprites, particles and the scene's `Scene` effects, before TAA/FSR |
| `Hdr` | HDR color, display resolution | after TAA/FSR and the scene's `Hdr` effects (bloom, depth of field, motion blur); before auto exposure and tonemapping |
| `Ldr` | tonemapped image | after the scene's `Ldr` effects, before the debug overlay and anti-aliasing |
| `Output` | the final image, drawn in place | after anti-aliasing, before frame generation and the HUD |

Scene post effects ([`.mpost.ron`](../game/post-effects.md)) are data, not nodes. Bloom, depth of field, motion blur
and tonemapping are effects too: their files in [`res/post`](../../res/post) are embedded at build time and named
`engine://post/...`. [`effects.rs`](../../crates/mochi_rendering/src/system/effects.rs) builds their pipelines once
per shader, output format and blend mode, packs every enabled effect's parameters into one buffer per frame in flight,
and adds their passes at the matching stage, ahead of the nodes there. A mip loop records all its levels in one graph
pass. Exported textures go to later effects by name. The `Tonemap` stage runs one effect (the scene's first, or the
engine's), writing straight to the output when nothing follows it. Auto exposure stays a fixed pass between the `Hdr`
and `Tonemap` stages. The asset manager loads an effect with the code of its pass shaders into
`PostEffectSlot::loaded`.

## Scene sessions and the host

Scenes are edited on a host ([`mochi_server`](../../crates/mochi_server/src/host.rs)), and Studio is always its client:
in local mode the host runs in Studio's process, and with `--server` it is a `mochi-server` on the other end of a TCP
connection. Both speak the same messages ([`wire.rs`](../../crates/mochi_server/src/wire.rs)), so local and remote
mode share one code path. MCP clients are sessions of the same host, so tools behave the same in both.

Every change is a list of ops ([`mochi_editor/src/ops.rs`](../../crates/mochi_editor/src/ops.rs)) addressed by entity
id: insert, remove, replace an entity, or set one component entry of an entity or of a prefab instance's override.
Applying an op returns its inverse. UI commands and MCP tools build ops through `Tx`
([`tx.rs`](../../crates/mochi_editor/src/tx.rs)), which applies them to a `SceneDoc` as it goes, so later steps of the
same edit see earlier ones.

- **Host side.** `SceneSession` ([`session.rs`](../../crates/mochi_editor/src/session.rs)) checks the locks an edit
  needs, applies it, numbers it with the scene's version and records it in the author's own undo history, then the
  host sends it to every session that has the scene open. Locks ([`locks.rs`](../../crates/mochi_editor/src/locks.rs))
  are per entity and component, held for a few seconds after the last edit. Undo replays a step's inverse, refused
  when another session has changed the same thing since.
- **Studio side.** `ClientScene` ([`client.rs`](../../crates/mochi_server/src/client.rs)) applies Studio's own edits at
  once and keeps them until the host confirms them. An edit from someone else is applied under the ones still on
  their way: those are taken back, the other edit applied, then they are applied again. A gap in versions or a
  refused edit reloads the scene from the host.

Studio turns the `DocChange`s that applying ops reports into viewport updates
([`editor/scene.rs`](../../crates/mochi_studio/src/editor/scene.rs)). Host messages wait in an inbox until the UI thread
drains it. In remote mode, Studio mirrors the project's files into the user cache folder and refetches the files
the server reports as changed.
