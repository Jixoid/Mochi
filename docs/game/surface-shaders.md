# Surface shaders

> **Stability:** Evolving

A material is drawn by the engine's PBR shader ([`pbr.qw`](../../res/shaders/pbr.qw)) unless it names a shader of its
own in `shader`:

```ron
(
    base_color: (0.2, 0.8, 1.0, 1.0),
    shader: Some("shaders/holo_stripes.qw"),
)
```

The shader is a `.qw` file of a `shaders/` folder, or an `Object Surface` graph from Studio's shader builder
(`.mshader.ron`). A file can have a `![fragment]` function, a `![vertex]` function or both; the engine's own shader does
what the file leaves out. The output of a fragment shader is linear HDR color with alpha.
[`examples/shader_test`](../../examples/shader_test) has a fragment shader, a graph, a shader that uses the engine's
lighting with parameters, and a vertex shader.

## Shader files

A `.qw` file in a folder named `shaders`, or in a folder below it, is shader code; every other `.qw` file is a script.
A shader file may hold several entry points with any names. Their attribute (`![vertex]`, `![fragment]`,
`![compute]`) gives the stage. A file without entry points is a module for the others.

A reference names the entry point after a `#` when the file has more than one of a stage, and one of each stage with a
comma between them (`air.qw#fall,drop`). A stage with several entry points and none of them named is left to the engine:

```ron
shader: Some("shaders/cloth.qw#silk"),
```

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
- the material values (`PbrMaterialData`), which `pc.material()` gives.

[`lib/scene_frame.qw`](../../res/shaders/lib/scene_frame.qw) has the frame's camera, lights and clock
(`pc.scene_address.time()`, `delta_time()`). Use these types instead of copying them, so a shader keeps working when
the engine changes them. A project folder named `mochi` next to the shader replaces the engine's library.

## The engine's lighting

[`lib/pbr.qw`](../../res/shaders/lib/pbr.qw) is the PBR shader in two calls: `material_surface` reads the material and
its textures, and `shade` lights the result with the scene's lights, shadows, sky, indirect light, ambient occlusion and fog. A shader
of your own changes the `Surface` between them:

```qw
mod mochi;

use core::gpu::*;
use mochi::mesh::ObjectPushConstants;
use mochi::pbr::{Fragment, material_surface, shade};

![fragment]
pub fun wet(
	![builtin: frag_coord] coord: vec4,
	![loc = 0] world_pos: vec3,
	![loc = 1] normal: vec3,
	![loc = 2] color: vec4,
	![loc = 3] uv: vec2,
	![loc = 4] tangent: vec4,
	![push_constant] pc: ObjectPushConstants,
	![group = 0, binding = 0] textures: &[Texture2D],
	![group = 0, binding = 1] cubemaps: &[TextureCube],
	![group = 0, binding = 2] samplers: &[Sampler],
	![group = 0, binding = 3] volumes: &[Texture3D],
) -> ![loc = 0] vec4 {
	let frag = Fragment::new(coord, world_pos, normal, color, uv, tangent);
	var surface = material_surface(pc, frag, textures, samplers);
	surface.roughness = 0.1; // wet
	shade(pc, frag, surface, textures, cubemaps, samplers, volumes)
}
```

`reflected_light(surface, v, l)` is the light one direction adds, for a light the engine does not know about.

## Vertex shaders

A `![vertex]` function moves the vertices of the object. `pc.vertex(vid, iid)` gives the vertex in world space, in the
pose of its skeleton, and `pc.project(v)` turns it into the output that the fragment shader reads:

```qw
mod mochi;

use core::gpu::*;
use mochi::mesh::{ObjectPushConstants, VsOut};

![vertex]
pub fun wave(
	![builtin: vertex_index] vid: u32,
	![builtin: instance_index] iid: u32,
	![push_constant] pc: ObjectPushConstants,
) -> VsOut {
	var v = pc.vertex(vid, iid);
	v.world_pos.y += (v.world_pos.x * 4.0 + pc.scene_address.time()).sin() * 0.1;
	pc.project(v)
}
```

The fields of `v` are `world_pos`, `normal`, `tangent`, `uv`, `color` and `local_pos` (the position in the object). Set
`normal` too when the surface turns, or the light stays as it was.

The same function draws the depth and the shadows of the object, so its shadow moves with it. In a shadow pass
`pc.project` projects for the light. Do not use `scene.view_proj` for the output position.

The engine knows only the bounds of the mesh. `bounds_padding` says how far the shader moves a vertex out of them, in
world units, so that the object is not culled while a part of it is in sight:

```ron
(
    shader: Some("shaders/curtain.qw"),
    bounds_padding: 0.6,
)
```

A shape that bends needs enough vertices: `Plane(size: (3.6, 2.6), segments: 64)` is a plane of 64 × 64 squares.
[`curtain.qw`](../../examples/shader_test/shaders/curtain.qw) is a complete example.

## Parameters

`params` gives the shader values of its own. They have a type, a name and optionally the range of the slider in
Studio's material editor:

```ron
(
    shader: Some("shaders/pulse.qw"),
    params: [
        (name: "line_color", value: Color((0.2, 1.6, 2.4, 1.0))),
        (name: "speed", value: Float(0.4), range: Some((0.0, 4.0))),
    ],
)
```

The types are `Float`, `Vec2`, `Vec3`, `Vec4`, `Color`, `Int` (`i32`) and `Bool` (a `u32` that is 0 or 1). The shader
declares a struct with a field for each, in the same order, and reads it from the material:

```qw
![layout: scalar, derive(Copy)]
struct Params {
	line_color: vec4;
	speed: f32;
}

let params = pc.material().params::<Params>();
```

A material has room for 512 bytes of parameters; what it does not set is zero. Scripts reach a parameter as the
property `param:<name>`, which can be tweened too:

```qw
me.set_value("param:speed", 2.0);
me.tween_value("param:speed", 0.0, 1.5, "OutQuad");
```

Objects that use the same material file share its values.

## Replacing the PBR shader

To change every material, copy the engine's PBR shader into the project and make it the default:

```bash
mochi eject pbr          # writes shaders/pbr.qw
```

```ron
// mochi.ron
rendering: RenderingConfig(
    default_surface_shader: Some("shaders/pbr.qw"),
),
```

Every material without its own `shader` then uses the copy, in the game and in Studio. The copy imports the engine
library as `mochi`, so it calls the engine's lighting until you replace it.

A cooked shader is rebuilt when its file, a module it imports, the engine library or QW changes. Studio's viewport follows
while you edit.

Current limits:
- **Motion:** TAA, FSR and motion blur know the motion of the camera, of objects and of skeletons, but not of an object
  whose vertices a shader moves. Fast motion of such an object leaves a trail in TAA and FSR.
- **Textures:** a material has the four textures of the PBR material; `params` can't hold one.
