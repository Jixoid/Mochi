# Surface shaders

> **Stability:** Evolving

A material is drawn by the engine's PBR shader ([`pbr.frag.qw`](../../res/shaders/pbr.frag.qw)) unless it names its
own fragment shader in `shader`:

```ron
(
    base_color: (0.2, 0.8, 1.0, 1.0),
    shader: Some("shaders/holo_stripes.frag.qw"),
)
```

The shader is a `.frag.qw` file or an `Object Surface` graph from Studio's shader builder (`.mshader.ron`). It runs
after the engine's PBR vertex shader, and its output is linear HDR color with alpha.
[`examples/shader_test`](../../examples/shader_test) has one of each.

## The engine shader library

A project shader that declares `mod mochi;` can import the engine's shader library, the same modules the engine's
shaders use ([`res/shaders/lib`](../../res/shaders/lib)):

```qw
mod mochi;

use core::gpu::*;
use mochi::mesh::ObjectPushConstants;
use mochi::math::clamp_f32;
```

[`lib/mesh.qw`](../../res/shaders/lib/mesh.qw) is the contract between the engine and a surface shader. It lists:
- the vertex outputs the shader reads (locations 0–4);
- the texture, cubemap and sampler bindings;
- the push constants (`ObjectPushConstants`);
- the material values (`PbrMaterialData`).

[`lib/scene_frame.qw`](../../res/shaders/lib/scene_frame.qw) has the frame's camera and lights. Use these types instead
of copying them, so a shader keeps working when the engine changes them. A project folder named `mochi` next to the
shader replaces the engine's library.

## Replacing the PBR shader

To change how every material is lit, copy the engine's PBR shader into the project and make it the default:

```bash
mochi eject pbr.frag          # writes shaders/pbr.frag.qw
```

```ron
// mochi.ron
rendering: RenderingConfig(
    default_surface_shader: Some("shaders/pbr.frag.qw"),
),
```

Every material without its own `shader` then uses the copy, in the game and in Studio. The copy imports the engine
library as `mochi`, so it keeps the engine's types. Its lighting code is yours.

Current limits:
- **Recooking:** a cooked shader is rebuilt when its own file changes, not when a module it imports does. After an
  engine update, run `mochi compile --force`.
- **No callable lighting:** the engine's lighting can't be called as a function from a custom shader yet. The shader
  compiler can't pass the bindless texture arrays to a function when it targets DirectX. So to keep the engine's
  lighting and change only the surface, copy the PBR shader and edit the part that reads the material.
- **Vertex shaders:** every material uses the engine's vertex shader.
