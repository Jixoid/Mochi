# Mochi Documentation

Mochi is a 3D game engine written in Rust. These docs are split by audience:

- **[Making games](#making-games):** you build a project with the `mochi` CLI, Mochi Studio and QW scripts.
- **[Working on the engine](#working-on-the-engine):** you change the Rust crates in this repository.

Mochi is young and its APIs and file formats still change between versions. Pages say how much they can be trusted
(see [Stability tags](#stability-tags)), and for details that change often they link to the source file that defines them
instead of copying it.

## Making games

| Page | What it covers |
|---|---|
| [Getting started](game/getting-started.md) | Install the tools, create a project, run it |
| [Examples](game/examples.md) | The sample projects in `examples/` and what each one demonstrates |
| [Input](game/input.md) | Actions driven by keys, mouse buttons and gamepads |
| [2D sprites](game/sprites.md) | Orthographic cameras, sprites, sprite sheets and their animations, tilemaps, light on sprites, pixel art |
| [Timelines](game/timelines.md) | Moving entities, lights and cameras with keys, sounds and events over time |
| [HUD](game/hud.md) | Text, shapes and images over the scene |
| [Post effects](game/post-effects.md) | The post-process effect list, `.mpost.ron` files and pass shaders |
| [Global illumination](game/global-illumination.md) | Light that goes on from surface to surface |
| [Particles](game/particles.md) | Emitters, collision, turbulence, trails, emitters that react to others |
| [Sub viewports](game/sub-viewports.md) | Cameras that draw into an image: monitors, maps, photos |
| [Fog](game/fog.md) | Height fog, volumetric fog with light shafts, fog in one place |
| [Surface shaders](game/surface-shaders.md) | Material shaders, the engine shader library, replacing the PBR shader |
| [Mochi Studio](game/studio.md) | The editor: scenes, Play, and the editors for materials, animation, sprites, tiles and pixels |
| [AI agents in Studio (MCP)](game/mcp.md) | Letting MCP clients such as Claude Code read and edit scenes |
| [Working together](game/collaboration.md) | `mochi-server`: several people and agents editing the same project |

## Working on the engine

| Page | What it covers |
|---|---|
| [Building](engine/building.md) | Toolchain, external tools, cargo features, cross-compiling |
| [Architecture](engine/architecture.md) | Crate layers, dependency rules, the frame loop |
| [Self-test & CI](engine/self-test-and-ci.md) | What `cargo self-test` checks and how CI runs it |
| [Adreno driver notes](engine/adreno.md) | Faults of Qualcomm's Vulkan driver and how to find more |
| [Writing docs](engine/writing-docs.md) | How these pages are organized and kept accurate |

## Stability tags

Every page starts with one of these tags:

| Tag | Meaning |
|---|---|
| **Stable** | Unlikely to change. The page explains it fully. |
| **Evolving** | The concepts hold, the details move. The page explains the ideas; exact fields and signatures are in the linked source. |
| **Volatile** | Changes often. The page gives an overview and points to the source of truth. |

When a page and the code disagree, the code wins. Please fix the page in the same change.
