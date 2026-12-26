# Mochi Studio

> **Stability:** Evolving

Mochi Studio is the editor. Mochi Hub starts it for a project, as `mochi studio <project folder>` does. It opens with the
**Welcome** page: the start scene, the files that were open last, and buttons for new ones. A switch there opens the last
scene instead, and `mochi studio <scene>` opens that scene at once. This page shows what Studio can do; the shortcuts are under **Help > Keyboard Shortcuts** (`F1`), from
[`actions.rs`](../../crates/mochi_studio/src/editor/actions.rs).

## Finding things

`Ctrl+P` opens **Go to Anything**: type a part of a command, an entity or a file. Enter runs the command, selects the
entity or opens the file. A double click on a file in **File System** opens it too, a right click shows what else can be
done with it (new files, rename, duplicate), and one click shows a preview in the Inspector.

## Scenes

- Click an entity in the viewport to select it. Shift or Ctrl adds more. A right click opens its menu.
- Drag a file from **File System** into the viewport to put it there: a model, a prefab, a sprite.
- Copy, paste, duplicate, group, rename and delete work on everything selected, also in the hierarchy.
- **2D** (`Ctrl+2`) looks straight at the XY plane, for scenes made of [sprites](sprites.md). The right button moves the
  view and the wheel zooms to the pointer.

## Play

**Play** (`F5`) runs the game in the viewport, with its scripts, physics, sound, keyboard, mouse and gamepads, seen
through its own camera. Changed scripts are compiled first; if that fails, the errors are in the console and the game does
not start. Stopping brings the scene back as it was.

| Key | While playing |
|---|---|
| `F5` | Stop |
| `F7` / `F8` | Pause / go one frame on |
| `F9` | Look around with the editor's camera; the game gets no input until you press it again |
| `Escape` | Frees the mouse when the game holds it (the game gets the key too) |
| `F6` | Run the saved project in a window of its own |

Scripts are native code that runs inside Studio, so a script that crashes takes Studio with it. Studio keeps a copy of
the unsaved scene before each run and offers it the next time you open the scene.

## Editors for files

Each file opens in a tab with its own undo history and `Ctrl+S`. Saving in an editor with fields
writes the file again, which drops the comments in it; the console says so when you open one that has some.

| File | What the tab does |
|---|---|
| Material (`.mmaterial.ron`) | All values with a live preview on a sphere, cube, cylinder or plane. **Play** lets the time of a moving shader run |
| Model (`.glb`, `.gltf`) | Turns the model, plays its clips on a timeline, lists bones, materials and size |
| Animation graph (`.manimgraph.ron`) | Parameters, layers, states, blends, transitions and events. The graph plays on a model while you edit it, with controls for its parameters |
| Timeline (`.mtimeline.ron`) | Keys of any field over time, events and sounds, shown in the open scene. Record turns gizmo and Inspector edits into keys. See [Timelines](timelines.md#in-mochi-studio) |
| Image (`.png`, `.bmp`, `.tga`) | Pixel drawing, see below |
| Sprite sheet (`.msprite.ron`) | Grid, clips (click the cells in order), events, points and the shapes of tiles, with the clip playing |
| Tilemap (`.mtilemap.ron`) | Painting with the tiles of a sheet |
| Script and shader (`.qw`), other text | A code editor, see below |

**Drawing pixels:** pencil, eraser, line, rectangle, ellipse, fill, color picker and selection, each with a key shown on
its button. The right button erases, Ctrl picks the color under the pointer, `[` and `]` change the size of the brush.
**Mirror** draws both halves at once, inside a cell when a sprite sheet uses the image. **Create a Normal Map** makes a
map from the shape and shades of the sprite, so that lights give it depth.

**Painting tiles:** drag over the sheet to pick one tile or a block of them, then paint, or fill a rectangle or an area
with it. `X`, `Y` and `R` flip and turn what is painted, and **Pick** takes a block from the map.

**Adding components:** **+ Add** at the top of the Inspector (`Ctrl+Shift+A`) opens a window with all components the entity
does not have, by category and with a description. Type to search in all categories; `Enter` or a double click adds one.

**Writing code:** scripts, shaders, `mochi.ron` and other text files open in the code editor. **Open as Text** in the
right-click menu opens any `.ron` file there, and keeps its comments. A saved shader shows in the scene at once, a saved
script with the next Play.

| Key | In the code editor |
|---|---|
| `Ctrl+F` / `Ctrl+H` | Find / replace; `F3` and `Shift+F3` go to the next and the previous match |
| `Tab` / `Shift+Tab` | Indent the selected lines / take the indent back |
| `Ctrl+/` | Turn the selected lines into comments and back |
| `Alt+Up` / `Alt+Down` | Move the selected lines |
| `Ctrl+Shift+D` / `Ctrl+Shift+K` | Duplicate / delete the selected lines |
| `F12`, `Ctrl` + click | Go to the definition; on the definition itself, list the uses |
| `Shift+F12` | List the uses |
| `F2` | Rename everywhere in the project |
| `Ctrl+Shift+F` | Format the file |
| `Ctrl+Space` | Show completions |

For `.qw` files Studio runs QW's language server (`qw lsp`, part of the QW compiler) in the background. It shows errors
while you type, colours names by what they are, completes names, and shows types and parameters. The right-click menu has
its commands too. Going to a function of the engine opens the engine's source, which is read-only. Without the server (no QW
installed, on Android, or after it crashed several times) the editor completes words of the file only, and the Console says why.

AI agents can draw images and paint tilemaps as well, see [AI agents in Studio](mcp.md).

## Settings

**Project > Project Settings** has the pages on the left and a search field on top, which finds a page by what is on it.
The pages under **Project** are the project's `mochi.ron`: name and start scene, window, rendering, backends, input
actions and audio buses. The pages under **Studio** are yours, for all projects on this computer: the theme (dark or
light, accent color, corners) and whether Studio opens the last scene at start. The theme changes at once; **Cancel**
takes it back.

## Exporting

**Project > Export** shows the platforms on the left and the settings of the chosen one on the right. **Export** writes
the game and shows its log below; **Stop** ends it. The dialog can be closed meanwhile: the export goes on, and opening
the dialog again shows it. Only saved files are exported.

Studio on Linux and on Windows exports for all of them:

- **Linux, Windows:** a folder with the game and everything it needs, to zip and share. A Windows game needs `dxc` (the
  [DirectX Shader Compiler](https://github.com/microsoft/DirectXShaderCompiler/releases)) in the `PATH`. Windows cannot
  mark files as programs, so players of a Linux game made there run `chmod +x` on it once.
- **Android:** an APK. It needs the Android SDK and NDK and a JDK. Without a keystore the game gets a
  debug key and can be debugged; for a store, give your keystore and its key alias, and raise the version code with
  each release. If a phone with an Adreno GPU (Qualcomm Snapdragon) cannot show the game, let it bring its own graphics driver;
  see [Adreno driver notes](../engine/adreno.md#the-driver-in-the-game). A game that cannot start says why on the screen.

QW and its linker (`ld.lld`; for Android the one of the NDK) compile the scripts on your computer. The page of a platform tells what is missing.

The engine for the platform is an *export template*. The first export downloads it from the
[release](https://github.com/Jixoid/Mochi/releases) of your Mochi version, checks it and keeps it in your data folder
(`~/.local/share/mochi/templates`, on Windows `%APPDATA%\Mochi\data\templates`), so later exports work offline. Two
ways around the download: `mochi export --template <folder>` uses an engine you give, and `MOCHI_TEMPLATE_URL` names
another place with the files of the release. A Mochi that you built from changed source code builds its templates too,
because those of the release would not fit; see [Export templates](../engine/building.md#export-templates).

The settings are saved in `mochi.ron` under `export`, except the passwords, which are never written. `mochi export` uses
the same settings on the command line; it takes the passwords from `MOCHI_KEYSTORE_PASSWORD` and `MOCHI_KEY_PASSWORD`.
