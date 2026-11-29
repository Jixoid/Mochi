# Mochi

A 3D game engine written in Rust, developed under QAOS. Mochi brings together a Vulkan-based renderer, a modular scene and asset workflow, built-in physics and audio, and a visual editor (**Mochi Studio**) powered by Nimbus.

Other languages: [tr](README.tr.md)

---

## What's Inside

- **3D Rendering:** Physically-based rendering on Vulkan with directional, point, and spot lights, shadows, and configurable anti-aliasing.
- **Scenes & Assets:** Entity-component scenes, glTF/GLB model importing, and readable `.ron` files for projects and scenes.
- **Mochi Studio:** A visual editor and project hub built with Nimbus for browsing projects, inspecting scenes, and previewing 3D viewports.
- **Physics, Audio & Scripting:** Built-in physics simulation, cross-platform audio playback, and scripting support.
- **CLI Workflow:** Simple commands to create projects, import assets, run scenes, or launch the editor.

---

## Getting Started

Launch Mochi Studio:

```bash
cargo run -- studio
```

Run a project or scene:

```bash
cargo run -- run path/to/project
```

Create a new project:

```bash
cargo run -- init my_project
```

---

## Visuals

![Mochi Studio](images/MochiStudio.png)
*Mochi Studio.*

![Damaged Helmet](images/DamagedHelmet.png)
*PBR rendering test.*

---

## License

This project is licensed under the GNU General Public License version 3 (GPL3).

Copyright (c) 2025-2026 Kadir Aydın.

---

## QAOS

Built with ❤️ by the open-source community.
