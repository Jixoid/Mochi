# Post effects

> **Stability:** Evolving

A post effect is a chain of fullscreen shader passes described by a `.mpost.ron` file. The scene's `PostProcess`
setting (on the `Environment` entity) lists the effects to run, in order:

```ron
"PostProcess": (
    effects: [
        (effect: "post/chromatic_hdr.mpost.ron"),
        (effect: "engine://post/bloom.mpost.ron", params: [(name: "intensity", value: (0.35, 0.0, 0.0, 0.0))]),
        (effect: "engine://post/tonemap.mpost.ron"),
        (effect: "post/noir_mix.mpost.ron", params: [(name: "amount", value: (0.35, 0.0, 0.0, 0.0))]),
    ],
),
```

In Studio, the `PostProcess` section of the Environment shows each effect with its parameters, read from the effect
file, and has buttons to reorder, reset, remove and add effects. Each entry can be switched off with `enabled: false`. `params` changes parameters from the defaults in the effect file.
A value always has four numbers; a parameter uses as many as its type needs. A switched-off or missing effect costs
nothing. A scene without the setting runs bloom and tonemapping.

[`examples/shader_test`](../../examples/shader_test) has one effect written in QW and one built in the PurplePrint shader
builder.

## Built-in effects

The engine's effects live under `engine://post/`. Their files, with every parameter and its default, are in
[`res/post`](../../res/post) and their shaders in [`res/shaders`](../../res/shaders).

| Effect | Stage | What it does |
|---|---|---|
| `engine://post/bloom.mpost.ron` | `Hdr` | Blurs the bright parts and exports the result as `bloom` |
| `engine://post/depth_of_field.mpost.ron` | `Hdr` | Blurs what is out of focus |
| `engine://post/motion_blur.mpost.ron` | `Hdr` | Blurs along screen-space motion |
| `engine://post/tonemap.mpost.ron` | `Tonemap` | Adds `bloom`, applies exposure, white balance, contrast, saturation, the tonemapper (ACES, AgX, Reinhard, Neutral, none) and vignette |

Exposure (manual and automatic) is the scene's `Exposure` setting, and screen-space ambient occlusion is its
`AmbientOcclusion` setting. Neither is an effect: every effect gets the exposure with its push constants, and ambient
occlusion feeds lighting.

### Changing a built-in effect

`mochi eject bloom` (or **Copy to project** on the effect in Studio's inspector) copies the effect into the project:
`post/bloom.mpost.ron` and its pass shaders next to it. The copy points at the copied shaders, which import the engine
shader library as `mochi` ([Surface shaders](surface-shaders.md#the-engine-shader-library)). Studio also points the
scene's entry at the copy; from the CLI, change the path yourself. A cooked shader is rebuilt when its file,
a module it imports or the engine library changes. A `lib` folder next to shader files holds your own shader modules,
so it is not compiled as scripts.

Scripts switch effects and set parameters by path or file name
([`mochi.qw`](../../crates/mochi_script/src/mochi.qw)):

```qw
set_effect_enabled("bloom", false);
set_effect_param("tonemap", "vignette_intensity", 0.45);
```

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
        (shader: "shaders/glow.qw#shrink", inputs: ["color"], output: "half"),
        (shader: "shaders/glow.qw#add", inputs: ["color", "half"]),
    ],
)
```

The full schema and its checks are in [`crates/mochi_files/src/mpost.rs`](../../crates/mochi_files/src/mpost.rs).

- **`stage`** is where the effect runs. Effects at the same stage run in the order of the list.

  | Stage | Image | Runs |
  |---|---|---|
  | `Scene` | HDR scene color, render resolution | after the forward pass and particles, before TAA/FSR |
  | `Hdr` | HDR color, display resolution | after TAA/FSR, before auto exposure and tonemapping |
  | `Tonemap` | HDR color in, the display image out | once: the first enabled effect at this stage, or the engine's tonemap effect when the list has none |
  | `Ldr` | the tonemapped image | after tonemapping, before FXAA/SMAA and the HUD |

- **`params`** have a name, a type with its default value (`Float`, `Vec2`, `Vec3`, `Vec4`, `Color`, `Int`, `Bool`)
  and an optional slider range for the editor.
- **`textures`** are intermediate images. `scale` is relative to the stage's image, and `format` defaults to the
  stage's (`Rgba16F`, `Rgba8`, `Rg16F`, `R16F` and `R32F` are also available). A texture with `history: true` is kept
  across frames. A pass that reads it before any pass of the frame wrote it gets last frame's image. With `mips: N`
  the texture is a chain of up to N levels, each half the size of the one before.
- **`passes`** run in order. Each one reads up to 8 textures, by name, and writes one. `color`, `depth` and
  `velocity` (screen-space motion) can always be read. A pass that writes `color` replaces the image that later passes
  and later effects see. `blend: Add` adds to the output instead of replacing it. `mips: Some(Down)` runs the pass for
  levels 1, 2, ... of its output chain, reading the level above; `mips: Some(Up)` runs it from the second-smallest
  level up to level 0, reading the level below. [`bloom.mpost.ron`](../../res/post/bloom.mpost.ron) uses both.
- **`exports`** makes textures available to later effects of the frame, which list them in **`imports`** and read them
  by name. An import whose effect did not run is an invalid input (see `valid` below). An effect must write `color` or
  export something.

## Writing a pass shader

A pass is a fragment shader: a `![fragment]` function in a `.qw` file of a `shaders/` folder, or a post-process shader
graph (`.mshader.ron`). The functions may have any name, and one file can hold all passes of an effect; the reference
names the function after a `#` when the file has more than one. Every pass gets the same push constants:

```qw
![layout: scalar]
struct Params {
	pub intensity: f32;   // the effect's params, in order, tightly packed
}

![layout: scalar]
struct Push {
	pub scene_addr: uvec2;        // the frame's scene data (camera, lights)
	pub params: BufPtr<Params>;
	pub exposure_addr: uvec2;     // auto exposure state (res/shaders/lib/auto_exposure.qw) when auto_exposure != 0
	pub inputs: [u32; 8];         // bindless texture ids of the pass's inputs, in order
	pub width: u32;               // size of the texture (level) being written
	pub height: u32;
	pub src_width: u32;           // size of inputs[0]
	pub src_height: u32;
	pub time: f32;
	pub delta_time: f32;
	pub frame: u32;
	pub valid: u32;               // bit i: input i exists and holds an image (not a missing import, missing
	                              // velocity or a history texture with nothing in it yet)
	pub mip: u32;                 // the level a mip loop writes
	pub exposure: f32;            // the scene's exposure multiplier
	pub auto_exposure: u32;
	pub _pad: u32;
}
```

Read the parameters through a local copy of the pointer, `let params = pc.params; params.^.intensity`: QW currently
emits invalid SPIR-V for `pc.params.^.intensity`. Sample an input with
`u_textures[pc.inputs[0] as usize].sample(u_samplers[0], uv)`. Pass shaders can use the engine's shaders
(`engine://shaders/tonemap.qw`, `engine://shaders/bloom.qw#upsample`). Sampler 0 is linear and sampler 1
is nearest. In a shader graph, `Screen Color`, `Scene Depth` and `Velocity` read inputs 0, 1 and 2, and `Param N` reads
the N-th float parameter. List the inputs in that order in the effect file.

[`examples/shader_test/shaders/chromatic_hdr.qw`](../../examples/shader_test/shaders/chromatic_hdr.qw) is a
complete example.
