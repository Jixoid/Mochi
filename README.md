[![CI](https://github.com/Jixoid/Mochi/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Jixoid/Mochi/actions/workflows/ci.yml)
[![License](https://img.shields.io/github/license/Jixoid/Mochi)](LICENSE)
![Rust](https://img.shields.io/badge/rust-nightly-orange?logo=rust)

A 3D game engine written in Rust. Mochi brings together a Vulkan-based renderer, a modular scene and asset pipeline, pluggable physics and spatial audio backends, QW scripting, and a visual editor (**Mochi Studio**) powered by Nimbus.

Playable demos: [MochiDemos](https://github.com/Jixoid/MochiDemos)

Other languages: [tr](README.tr.md)

---

## What's Inside

- **3D Rendering & Animation:** Linear HDR physically-based rendering on Vulkan with automatic GPU instancing (identical mesh/material draws are merged across the forward, depth and shadow passes), a shared depth prepass (opaque surfaces are shaded once and SSAO reuses the depth), directional/point/spot lights, cascaded & spot shadows (static spot shadow maps are cached), Procedural/HDRI Skybox, Split-Sum IBL, Forward+ SSAO, exponential height fog, Bloom, histogram-based auto-exposure (eye adaptation), ACES/AgX/Reinhard/Neutral tonemapping, color grading, HDR particle systems (additive/alpha-blended, soft particles), configurable anti-aliasing (MSAA / FXAA / SMAA / TAA / FSR3 + Frame Gen), skeletal animation with cross-fade blending and timeline events, and a 2D HUD overlay pass.
- **Scenes & Assets:** Entity-component (ECS) scenes, glTF/GLB model importing, readable `.ron` project/scene files, and a compiled binary pipeline (`.masset`, `.mscene`, `.mpak`) with BC7/ASTC texture compression and VFS support.
- **Mochi Studio:** A visual editor and project hub built with Nimbus featuring a live 3D viewport with particle preview, transform gizmos, component inspector with multi-component copy/paste, asset browser (one-click HDRI sky import from `.hdr` files), console, and a GPU profiler panel (per-pass GPU timings, draw call/instance counts, VRAM usage).
- **Modular Physics, Audio & Scripting:**
  - **Physics (PHI):** Pluggable backends selectable via `--backend-phi` — **Baryon** *(default, pure Rust)*, **Jolt Physics**, **NVIDIA PhysX**, and **Dummy**, plus a backend-agnostic kinematic capsule `CharacterController` (slope limit, auto step-up, ground snapping).
  - **Audio (AHI):** Cross-platform 3D spatial audio powered by `cpal`.
  - **Scripting:** Built-in **[QW](https://github.com/Jixoid/QW)** scripting with scene, physics, particle, fog/exposure, HUD, and audio APIs.
- **CLI Workflow:** Simple commands to initialize projects, compile assets (parallel, incremental, with a cargo-style progress view; textures default to BC7), run/debug scenes, package `.mpak` archives, export builds, or launch Mochi Studio.

---

## Getting Started

> **Requirements:** Rust toolchain, Vulkan-capable GPU/driver, the **[QW compiler](https://github.com/Jixoid/QW)** (required to compile `.qw` project scripts), and `cmake` + a C++ compiler (`clang++` or `g++`) when building with the default Jolt and PhysX backends.

Launch Mochi Studio:

```bash
mochi studio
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

## Visuals & Demos

### Engine & Editor

![Mochi Studio](images/MochiStudioEditor.png)
*Mochi Studio — 3D viewport, gizmos, hierarchy, and inspector.*

![Damaged Helmet](images/DamagedHelmet.png)
*PBR rendering test.*

### Demo Games

![Corridor Loop](images/CorridorLoop.png)
*Corridor Loop — atmospheric first-person anomaly demo ([MochiDemos](https://github.com/Jixoid/MochiDemos)).*

![Overdrive Arena](images/OverdriveArena.png)
*Overdrive Arena — fast-paced arena shooter demo with physics and HUD ([MochiDemos](https://github.com/Jixoid/MochiDemos)).*

---

## License

This project is licensed under the GNU General Public License version 3 (GPL-3.0-only).

Copyright Kadir Aydın.

---

## QAOS

Built with ❤️ by the open-source community.
