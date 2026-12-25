[![CI](https://github.com/Jixoid/Mochi/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Jixoid/Mochi/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Jixoid/Mochi)](https://github.com/Jixoid/Mochi/releases/latest)
[![License](https://img.shields.io/github/license/Jixoid/Mochi)](LICENSE)
![Rust](https://img.shields.io/badge/rust-nightly-orange?logo=rust)

A 3D game engine written in Rust. Mochi brings together a Vulkan-based renderer, a modular scene and asset pipeline, pluggable physics and spatial audio backends, QW scripting, and a visual editor (**Mochi Studio**) powered by Nimbus.

Other languages: [tr](README.tr.md)

Playable demos: [MochiDemos](https://github.com/Jixoid/MochiDemos)

---

## What's Inside

- **3D Rendering & Animation:**
  - **PBR & Lighting:** Linear HDR Vulkan PBR, automatic GPU instancing, shared depth prepass, directional/point/spot lights, cascaded & cached spot shadows, Procedural/HDRI Skybox, and Split-Sum IBL. Per-material QW surface shaders importing the engine shader library, and a project-wide replacement for the PBR shader (`mochi eject pbr`).
  - **Post-Processing:** Forward+ SSAO, real-time global illumination without baking (distance field cascades around the camera, voxel cone tracing in a volume, or screen space), height fog and volumetric fog with light shafts and local fog volumes, cameras that draw into textures (monitors, maps, photos), histogram auto-exposure, and replaceable effect files for Bloom, Depth of Field, velocity-based Motion Blur and ACES/AgX/Reinhard/Neutral tonemapping with color grading, plus configurable anti-aliasing (MSAA / FXAA / SMAA / TAA / FSR3 + Frame Gen).
  - **Custom Shaders:** Post effects described by `.mpost.ron` files (multi-pass chains with intermediate and history textures and typed parameters, at the scene, HDR or tonemapped stage) and vertex and surface shaders per material, compiled from **[QW](https://github.com/Jixoid/QW)** to Vulkan SPIR-V.
  - **2D:** Sprites in the same scenes as 3D objects: orthographic camera, sprite sheets (`.msprite.ron`: animation clips, points that follow the frames, events), tilemaps with collisions (`.mtilemap.ron`), layers, pixel-art filtering, glow with bloom, physically based light and shadows on sprites with normal maps, hand-shaded tones and palettes, and script access to the world under the cursor.
  - **Effects & Animation:** GPU particles (HDR, soft, additive or sorted alpha-blended; turbulence, collision with the scene, trails, sub-emitters), skeletal animation with cross-fade blending and timeline events, animation state machines (`.manimgraph.ron`: parameters, transitions with conditions/exit time, 1D/2D blend spaces, masked override and additive layers, clip events; driven from QW), timelines (`.mtimeline.ron`: keys for any component field, sounds and events), property tweens (transform, light, camera, material, script variables; 31 easing curves, delays, loops, ping-pong, chaining), and a 2D HUD overlay pass.
- **Scenes & Assets:**
  - Entity-component (ECS) scenes and glTF/GLB model importing (models are turned to the engine's -Z forward at cook time; `forward: NegZ` keeps a model as authored).
  - Readable `.ron` project, scene, prefab, and shader-graph files (`.mscene.ron`, `.mprefab.ron`, `.mshader.ron`) plus `.qw` GPU shaders. Scenes and prefabs are generic entity trees: every component (transform and scene settings included) is a `#[derive(Component)]` type stored by name, prefab instances are expanded at load and can override, add or remove components of any prefab entity (or leave entities out), prefabs can be variants of other prefabs, and `mochi compile` validates components, values, file paths and override targets, and keeps scene settings on the scene's single Environment entity.
  - Compiled binary pipeline (`.mmesh`, `.mtexture`, `.mmaterial`, `.mscene`, `.mpak`) that cooks glTF, images and shaders as they are (optional `.meta.ron` import settings), with BC7/ASTC texture compression and VFS support.
- **Mochi Studio:**
  - **Startup:** Splash screen that loads native plugins and compiles the engine shaders from source into a per-user cache (packed games ship them in the `.mpak`, so they never need QW).
  - **Viewport & Workspace:** Live 3D viewport with particle preview, transform gizmos, persistent dock layouts, a 2D view, live reload of prefabs and assets changed on disk, console, and GPU profiler (per-pass timings, draw/instance counts, VRAM).
  - **Inspectors & Editors:** Scene hierarchy and a reflection-based Component Inspector that shows every registered component without per-component UI code (multi-component copy/paste), node-based **PurplePrint Visual Shader Builder** (`Post-Process` & `Object Surface` with live Save & Compile), and docked **Material Editor** tabs for `.mmaterial.ron`.
  - **Play in the Editor:** `F5` runs the game in the viewport with its scripts, physics, sound and input, with pause, single steps and a free camera; stopping brings the scene back.
  - **2D & Animation Tools:** Pixel drawing with palettes and generated normal maps, sprite sheet and clip editor, tilemap painting, model viewer with a clip timeline, an animation graph editor that plays on a model while you edit, and a timeline that records gizmo and Inspector edits as keys, and a code editor for scripts and shaders with errors as you type, completion, go to definition and rename. See [Mochi Studio](docs/game/studio.md).
  - **Prefabs:** Hierarchy shows prefab instances expanded; edits to their entities are stored as overrides (marked in the inspector, with Revert), and instances can be applied to their prefab, reverted, unpacked or opened. "Save as Prefab" turns an entity into an instance, and "Extract Materials" copies a model's materials into editable `.mmaterial.ron` files.
  - **AI Agents (MCP):** `mochi studio --mcp` lets MCP clients such as Claude Code (connected with `mochi mcp`) list, create, edit and delete entities and components in the open scene, live and with undo, while you work in it, and draw pixel art and tilemaps.
  - **Working Together:** `mochi server` hosts projects for several Studios (joined from Mochi Hub's Servers tab or with `mochi studio --server host:port`) and MCP clients at once: edits show up for everyone live, components being edited are locked, and each user undoes only their own edits.
  - **Asset Browser:** VFS tree with reload, one-click `.hdr` sky import, direct editor dispatch, and Move/Rename that updates every reference in the project (also `mochi mv`). Engine post effects can be copied into the project to edit (also `mochi eject`).
- **Modular Physics, Audio & Scripting:**
  - **Physics (PHI):** Pluggable backends selectable via `--backend-phi` — **Baryon** *(default, pure Rust)*, **Jolt Physics**, and **NVIDIA PhysX**; compound bodies built from colliders on child entities, joints (`Spring`, `Distance`, `Fixed`, `Hinge` with angle limits), plus a backend-agnostic kinematic capsule `CharacterController` (slope limit, auto step-up, ground snapping).
  - **Navigation:** Tiled navmeshes baked from static meshes and colliders with Recast/Detour (a `Navigation` component on the scene's Environment entity, baked by `mochi compile` or from Studio), with path finding, nearest-point, surface raycast and random-point queries from QW, `NavAgent` crowd agents (path following, local avoidance, separation, braking arrival; moved through the character controller when present), moving `NavObstacle`s carved in at runtime by tile rebuilds, `OffMeshLink` off-mesh links for jumps and ladders, and a navmesh overlay in the Studio viewport.
  - **Audio (AHI):** Cross-platform 3D spatial audio powered by `cpal`, with a lock-free mixer and a configurable bus hierarchy (`audio: (buses: [...])` in `mochi.ron`; volume, mute, solo, peak meters) and per-bus insert effects (filter, EQ, compressor, limiter, delay, reverb, distortion). `AudioSource`/`AudioListener` scene components with distance attenuation models and Doppler, scriptable buses, streaming playback for long music/ambience (decoded on a background thread), and a bus/effect editor in Project Settings.
  - **Input:** Named actions in `mochi.ron` driven by any number of keys, mouse buttons, gamepad buttons and sticks, edited in Project Settings and bound again from scripts.
  - **Scripting:** Built-in **[QW](https://github.com/Jixoid/QW)** scripting with scene, physics, particle, fog/exposure, HUD (text with TrueType fonts), and audio APIs, and QW's standard library.
- **CLI Workflow:** Simple commands to initialize projects, compile assets (parallel, incremental, with a cargo-style progress view; textures default to BC7), run/debug scenes, package `.mpak` archives, export desktop and Android builds, or launch Mochi Studio.

---

## Getting Started

> **Requirements:** A Vulkan-capable GPU/driver (or DirectX 12 on Windows) and the **[QW compiler](https://github.com/Jixoid/QW/releases)** with LLVM's `ld.lld` on `PATH` (required to compile `.qw` project scripts and custom GPU shaders).

Download pre-built installers and archives from [Releases](https://github.com/Jixoid/Mochi/releases) (Windows setup `.exe`, portable `.zip`/`.tar.gz`, or Arch Linux AUR `mochi-bin`). To build from source instead, see [Building](docs/engine/building.md).

Open Mochi Hub to pick, create or join a project (it starts Mochi Studio for you):

```bash
mochi hub
```

Run a project directly in debug mode (with optional physics backend override):

```bash
mochi debug path/to/project
mochi debug path/to/project --backend-phi jolt
```

Run a packaged `.mpak` archive:

```bash
mochi run path/to/game.mpak
```

Create a new project:

```bash
mochi init my_project
```

---

## Documentation

Guides for game developers and engine developers live in [`docs/`](docs/README.md). Start with
[Getting started](docs/game/getting-started.md) or the [Examples](docs/game/examples.md).

---

## Visuals & Demos

### Engine & Editor

![Mochi Studio](docs/media/MochiStudioEditor.png)
*Mochi Studio — 3D viewport, gizmos, hierarchy, and inspector.*

![Mochi Studio Shader Builder](docs/media/MochiStudioShader.png)
*Mochi Studio — node-based PurplePrint Shader Builder (`Object Surface` & `Post-Process` graphs compiled to SPIR-V via QW).*

![Damaged Helmet](docs/media/DamagedHelmet.png)
*PBR rendering test.*

### Demo Games

![Corridor Loop](docs/media/CorridorLoop.png)
*Corridor Loop — atmospheric first-person anomaly demo ([MochiDemos](https://github.com/Jixoid/MochiDemos)).*

![Overdrive Arena](docs/media/OverdriveArena.png)
*Overdrive Arena — fast-paced arena shooter demo with physics and HUD ([MochiDemos](https://github.com/Jixoid/MochiDemos)).*

---

## License

This project is licensed under the Mozilla Public License Version 2.0 (MPL-2.0).

Copyright Kadir Aydın.

---

## QAOS

Built with ❤️ by the open-source community.
