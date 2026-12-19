# Post effects

> **Stability:** Evolving

A post effect is a chain of fullscreen shader passes described by a `.mpost.ron` file. The scene's `PostProcess`
setting (on the `Environment` entity) lists the effects to run, in order:

```ron
"PostProcess": (
    effects: [
        (effect: "post/chromatic_hdr.mpost.ron"),
        (effect: "post/noir_mix.mpost.ron", params: [(name: "amount", value: (0.35, 0.0, 0.0, 0.0))]),
    ],
),
```

Each entry can be switched off with `enabled: false`. `params` changes parameters from the defaults in the effect file.
A value always has four numbers; a parameter uses as many as its type needs. A switched-off or missing effect costs
nothing.

[`examples/shader_test`](../../examples/shader_test) has one effect written in QW and one built in the PurplePrint shader
builder.

## The effect file

```ron
(
    stage: Hdr,
    params: [
        (name: "intensity", value: Float(0.012), range: Some((0.0, 0.05))),
    ],
    textures: [
        (name: "half", scale: 0.5),
    ],
    passes: [
        (shader: "shaders/glow_down.frag.qw", inputs: ["color"], output: "half"),
        (shader: "shaders/glow_add.frag.qw", inputs: ["color", "half"]),
    ],
)
```

The full schema and its checks are in [`crates/mochi_files/src/mpost.rs`](../../crates/mochi_files/src/mpost.rs).

- **`stage`** is where the effect runs. Effects at the same stage run in the order of the list.

  | Stage | Image | Runs |
  |---|---|---|
  | `Scene` | HDR scene color, render resolution | after the forward pass and particles, before TAA/FSR |
  | `Hdr` | HDR color, display resolution | after TAA/FSR, motion blur and depth of field, before bloom and tonemapping |
  | `Ldr` | the tonemapped image | after tonemapping, before FXAA/SMAA and the HUD |

- **`params`** have a name, a type with its default value (`Float`, `Vec2`, `Vec3`, `Vec4`, `Color`, `Int`, `Bool`)
  and an optional slider range for the editor.
- **`textures`** are intermediate images. `scale` is relative to the stage's image, and `format` defaults to the
  stage's (`Rgba16F`, `Rgba8`, `Rg16F`, `R16F` and `R32F` are also available). A texture with `history: true` is kept
  across frames. A pass that reads it before any pass of the frame wrote it gets last frame's image.
- **`passes`** run in order. Each one reads up to 8 textures, by name, and writes one. `color`, `depth` and
  `velocity` (screen-space motion) can always be read. A pass that writes `color` replaces the image that later passes
  and later effects see, and at least one pass must do so.

## Writing a pass shader

A pass is a fragment shader, either a `.frag.qw` file or a post-process shader graph (`.mshader.ron`). Every pass gets
the same push constants:

```qw
![layout: scalar]
struct Params {
	pub intensity: f32;   // the effect's params, in order, tightly packed
}

![layout: scalar]
struct Push {
	pub scene_addr: u64;          // the frame's scene data (camera, lights)
	pub params: BufPtr<Params>;
	pub inputs: [u32; 8];         // bindless texture ids of the pass's inputs, in order
	pub width: u32;               // size of the texture being written
	pub height: u32;
	pub time: f32;
	pub delta_time: f32;
	pub frame: u32;
	pub history_valid: u32;       // 0 while a history texture it reads holds nothing yet
}
```

Read the parameters through a local copy of the pointer, `let params = pc.params; params.^.intensity`: QW currently
emits invalid SPIR-V for `pc.params.^.intensity`. Sample an input with
`u_textures[pc.inputs[0] as usize].sample(u_samplers[0], uv)`. Sampler 0 is linear and sampler 1
is nearest. In a shader graph, `Screen Color`, `Scene Depth` and `Velocity` read inputs 0, 1 and 2, and `Param N` reads
the N-th float parameter. List the inputs in that order in the effect file.

[`examples/shader_test/shaders/chromatic_hdr.frag.qw`](../../examples/shader_test/shaders/chromatic_hdr.frag.qw) is a
complete example.
