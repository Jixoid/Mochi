# Getting started

> **Stability:** Evolving

This page takes you from an empty machine to a running Mochi project.

## Requirements

- **A Vulkan-capable GPU and driver.** On Windows, the DirectX 12 backend is also available.
- **The [QW compiler](https://github.com/Jixoid/QW).** Mochi scripts and shaders are written in QW. Mochi runs
  the compiler as a separate program, so it must be on your `PATH`. Studio and `mochi debug` also compile the engine's
  own shaders with it on first start (packed games don't need QW).
- **LLVM's `ld.lld`.** QW runs it to link each script into a shared library (`.so`, or `.dll` on Windows), so it must
  be on your `PATH` as well.

### Setting up QW

Download a pre-built release from [QW Releases](https://github.com/Jixoid/QW/releases):

- **Windows:** Run the setup installer (`qw-<version>-x86_64-pc-windows-gnu-setup.exe`), which installs QW and adds `bin/`
  to your `PATH`. A portable `.zip` archive is also available.
- **Arch Linux (AUR):** Install `qw-bin` (or build from the `PKGBUILD` attached to a QW release).
- **Other Linux / portable archive:** Extract the `.tar.gz` (or `.zip`) archive, put `bin/` on your `PATH`, and if
  needed point `QW_CORE`, `QW_STD` and `QW_SYS` at `libs/core`, `libs/std` and `libs/sys` (see
  [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) for an example).

The QW releases do not include `ld.lld`. On Linux, install your distribution's `lld` package. On Windows, install
[LLVM](https://github.com/llvm/llvm-project/releases) and put its `bin/` on your `PATH`, or install
`mingw-w64-ucrt-x86_64-lld` in MSYS2.

## Install Mochi

Mochi comes with two programs:

| Program | What it is |
|---|---|
| `mochi` | The command-line tool: create, compile, run, pack and export projects |
| `mochi-studio` | The visual editor |

Download a pre-built release from [Mochi Releases](https://github.com/Jixoid/Mochi/releases):

- **Windows:** Run the setup installer (`mochi-<version>-x86_64-pc-windows-msvc-setup.exe`), which installs `mochi` and
  `mochi-studio`, creates Start Menu shortcuts and optionally adds Mochi to your `PATH`. A portable `.zip` archive is
  also available.
- **Arch Linux (AUR):** Install `mochi-bin` (see [`packaging/arch/mochi-bin/PKGBUILD`](../../packaging/arch/mochi-bin/PKGBUILD)).
- **Other Linux:** Extract the `.tar.gz` archive and put `mochi`, `mochi-hub` and `mochi-studio` on your `PATH`.

`mochi hub` opens Mochi Hub, where you pick a recent project, create one or join a server; it starts the editor
(`mochi-studio`) for you. `mochi studio <scene>` opens the editor directly, and without a scene it opens the Hub. Both
look for the program next to the `mochi` binary first, then on your `PATH`.

> Want to build from source instead (for example, to work on the engine)? See [Building](../engine/building.md).

## Run an example

The Mochi repository includes sample projects in [`examples/`](../../examples). Clone the repository and try one first:

```bash
mochi debug examples/physics_test
```

`mochi debug` compiles the project's sources into its `target/` folder, then opens the start scene. The first run takes
longer: textures are compressed and scripts are compiled. Later runs only rebuild what changed.

[Examples](examples.md) lists what each project shows.

## Create a project

```bash
mochi init my_game
mochi debug my_game
```

`mochi init` needs an empty (or new) folder. It creates:

```
my_game/
  mochi.ron                project settings
  scenes/main.mscene.ron   start scene: environment, a camera and a directional light
  scripts/main.qw          script attached to the camera
  .gitignore               ignores target/ (skip git with --no-git)
```

### `mochi.ron`

The project file. A minimal one looks like this:

```ron
ProjectConfig(
	name: "my_game",
	version: "0.1.0",
	window: WindowConfig(
		title: "my_game",
		width: 1280,
		height: 720,
		vsync: true,
	),
	scene: SceneConfig(
		start_scene: "scenes/main.mscene.ron",
	),
)
```

Optional fields name the [input actions](input.md), set the anti-aliasing (`rendering: (anti_aliasing: Taa)`, which
`mochi init` writes) and the audio bus layout, and pick default backends (`rhi`, `phi`, `ahi`). All fields are defined in
[`crates/mochi_project/src/config.rs`](../../crates/mochi_project/src/config.rs).

### Scenes

A scene is a tree of entities. An entity has an id, a map of components (name to value) and optional children; a
component lists only the fields that differ from its defaults:

```ron
(
	entities: [
		(
			id: Entity(1),
			components: {
				"Name": "Sun",
				"Transform": (translation: (0.0, 10.0, 0.0)),
				"DirectionalLight": (color: (1.0, 0.95, 0.9), direction: (0.5, -1.0, 0.3)),
			},
		),
	],
)
```

Scene settings (sky, fog, post-processing, ambient light, gravity, navigation) are components of the entity that has
the `Environment` component. A scene has at most one such entity, and only it can hold scene settings: `mochi compile`
rejects them on other entities, in prefabs and in prefab instances. Studio offers them only on the Environment entity,
and does not delete, duplicate or save that entity as a prefab.

An entity with `prefab: "prefabs/crate.mprefab.ron"` places a copy (an instance) of that prefab. Its own components change
the prefab's root, `overrides` change the prefab's other entities by their id in the prefab, `removed` leaves entities
out, and its children are added to the root. In a change, a value lists only the fields it changes, and `None` removes the
component:

```ron
(
	id: Entity(9264418023351760127),
	prefab: "prefabs/crate.mprefab.ron",
	components: {"Name": "RedCrate", "Transform": (translation: (4.0, 0.4, -4.0))},
	overrides: [
		(target: Entity(88194331308270382), components: {"PointLight": (color: (1.0, 0.2, 0.2))}),
	],
)
```

A prefab whose root is itself an instance is a variant of that prefab. In Studio, edits to an instance's entities become
overrides automatically; the inspector marks them and can revert them, apply them to the prefab or unpack the instance.

Paths inside scene files (models, scripts, audio) are relative to the project root. A `Model` draws a mesh file or a
built-in shape, with optional materials per slot (unset slots keep the file's own material):

```ron
"Model": (mesh: Asset(path: "models/duck.glb")),
"Model": (mesh: Box(size: (1.0, 1.0, 1.0)), materials: ["materials/gold.mmaterial.ron"]),
```

A material (`.mmaterial.ron`) lists only what differs from the defaults, for example
`(base_color: (1.0, 0.8, 0.2, 1.0), metallic: 0.9, base_color_texture: Some("textures/gold.png"))`. Leaves, cloth and
the inside of a sky dome need `double_sided: true`; other surfaces are seen only from the front. Models, images and shaders are used as they are; to change how one is imported (scale, forward axis, mipmaps), add
`<file>.meta.ron` next to it, e.g. `models/duck.glb.meta.ron` with `(scale: 0.01)`. Components and their fields are the
`#[derive(Component)]` types listed in
[`crates/mochi_asset/src/components.rs`](../../crates/mochi_asset/src/components.rs); `mochi compile` reports unknown
components, bad values and missing files. You can also edit scenes in Mochi Studio instead of by hand: its inspector
shows every component the same way.

### Scripts

A script is a QW file attached to an entity with the `Scripts` component
(`"Scripts": (slots: [(path: "scripts/spin.qw")])`). It holds a state struct, implements the
`Script` trait for it, and gives the engine the first state in `mochi_script`:

```qw
use mochi::*;


struct Spin {
	speed: f32 = 50.0;
}

![C, export]
pub fun mochi_script(slot: &uniq Slot) { slot.fill(Spin {}); }


impl Spin: Script {
	fun update(&uniq self, me: Entity, dt: f32) { me.rotate(0.0, self.speed * dt, 0.0); }
}
```

`me` is the entity. Write only the methods you need: `start`, `update`, `fixed_update`, `destroy`, `collision_enter`,
`collision_exit`, `trigger_enter` and `trigger_exit`. Each entity has a state of its own.

A script can name project files in its text (`play_sound("audio/hit.wav", 1.0)`,
`hud_image("textures/title.png", ...)`); `mochi compile` finds images, models, fonts and scenes
between quotes and includes them. QW's standard library is there too, with `use std::...`.

Everything a script can call (`Entity`, `Vec3`, input, physics, audio, HUD, ...) is declared in
[`crates/mochi_script/src/mochi.qw`](../../crates/mochi_script/src/mochi.qw). The scripts in [`examples/`](../../examples)
are the best place to see the API in use.

## Everyday commands

| Command | What it does |
|---|---|
| `mochi debug [path]` | Compile what changed, then run. `-s <scene>` picks another start scene, `--backend-phi jolt` another physics backend. |
| `mochi record -o film.mp4 [path]` | Write what the game draws to a video (with `ffmpeg`) or, if the output is a folder, to a PNG for each frame. Every frame is one step of `--fps`, however slow the machine is, so films come out smooth and the same each time. `--from` and `--seconds` pick the part, `--size 1920x1080` the resolution. There is no sound. |
| `mochi compile [path]` | Compile into `target/` only. `-f` rebuilds everything, `--texture-format bc7\|astc\|none` picks texture compression. |
| `mochi pack -o game.mpak [path]` | Compile and pack the project into one `.mpak` archive. |
| `mochi run game.mpak` | Run a packed game. |
| `mochi unpack game.mpak --tree` | List or extract the files in an archive. |
| `mochi mv <from> <to>` | Move or rename a project file or folder and update every reference to it (scenes, prefabs, materials, sidecars, scripts). |
| `mochi eject <name>` | Copy an engine post effect (`bloom`) into `post/` or an engine shader (`pbr`) into `shaders/`, to change it. See [Post effects](post-effects.md#changing-a-built-in-effect) and [Surface shaders](surface-shaders.md#replacing-the-pbr-shader). |
| `mochi export [path]` | Build an Android APK with the export settings of the project. `-o game.apk` picks the file, `--check` only tells what is missing for it on this computer. See [Exporting](studio.md#exporting). |
| `mochi export --target desktop -o dist [path]` | Make a folder with the game for the platform you are on, ready to share. |
| `mochi hub` | Open Mochi Hub: recent projects, new projects and saved servers. |
| `mochi studio` | Open the editor (the Hub without a scene or `--server`). `--mcp` lets AI agents edit the open scene, see [AI agents in Studio](mcp.md); `--server <host:port>` edits a project on a `mochi-server`, see [Working together](collaboration.md). |
| `mochi mcp` | Connect an MCP client to a running Studio, or with `--server` to a `mochi-server` (register it as the client's server command). |
| `mochi server` | Host projects for several Studios and MCP clients (runs `mochi-server`), see [Working together](collaboration.md). |

Run `mochi <command> --help` for every flag.

Studio keeps its own files in the per-user folders of each platform ([`UserDirs`](../../crates/mochi_project/src/dirs.rs)):
the recent projects list and dock layout go to `$XDG_STATE_HOME/mochi` (`~/.local/state/mochi`) on Linux and
`%LOCALAPPDATA%\Mochi\state` on Windows. While a scene is open, Studio watches the project: saving a prefab elsewhere
updates its instances, and changing a texture, model, material or import sidecar reloads the viewport (not during Play).

On start, Studio shows a splash screen while it loads plugins and prepares the engine shaders. Plugins are native
libraries (`.so`, `.dll`) in `plugins/` next to the Studio binary, in `~/.local/share/mochi/plugins`
(`%APPDATA%\Mochi\data\plugins` on Windows), or in the project's `plugins/` folder. Compiled engine shaders are cached
in `~/.cache/mochi/shaders` (`%LOCALAPPDATA%\Mochi\cache\shaders`); the first start takes a few seconds longer.
What scripts are linked with is compiled once for all projects, in `scripts/` next to them.
Compiled GPU pipelines are cached next to them in `pso/`, so later starts skip the driver's pipeline compile. A packed
game keeps its own pipeline cache in a cache folder named after the project.

## Next steps

- [Examples](examples.md): find the sample closest to what you want to build.
- [Mochi Studio](studio.md): the editor and its tools.
- [MochiDemos](https://github.com/Jixoid/MochiDemos): complete small games built with Mochi.
