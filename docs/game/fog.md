# Fog

> **Stability:** Evolving

Fog is the `Fog` component of the scene's `Environment` entity, and off unless a scene switches it on. There are two
kinds. Height fog is a color that surfaces fade into, costs next to nothing and knows nothing about lights and walls.
Volumetric fog fills the space in front of the camera: sunlight falls through windows as shafts, lamps get a glow and a
visible cone, and things in the way throw shadows into it.

```ron
"Fog": (enabled: true, color: (0.8, 0.82, 0.86), density: 0.04, volumetric: true, volume_distance: 50.0),
```

| Field | Meaning |
|---|---|
| `color` | What surfaces fade into, and the tint of the light in volumetric fog |
| `density` | How much fog is in a meter at `base_height` |
| `height_falloff`, `base_height` | How fast the fog thins out above the base height |
| `start_distance` | Fog-free space around the camera |
| `max_opacity` | How much the fog may hide at most |
| `use_sky_color` | Multiplies `color` by the sky behind the fog |
| `sun_scattering` | The glow around the sun in height fog |
| `volumetric` | Switches the volumetric fog on |
| `volume_distance` | How far it goes; the height fog goes on behind it. A shorter distance is sharper |
| `anisotropy` | Where light goes in the fog: 0 to all sides, towards 0.9 lights glare when the camera looks at them, below 0 light comes back |
| `light_scattering` | How strongly lights show in the volumetric fog |

Scripts call `set_fog`, `set_fog_color` and `set_volumetric_fog`, and a [timeline](timelines.md) can move every field.

## Fog in one place

An entity with a `FogVolume` holds fog of its own: mist on the ground, smoke over a fire, a cloud in a cave. In Studio it
is **Fog Volume** in the Create menu. The scene's fog must be on and volumetric; its `density` may be 0.

```ron
"FogVolume": (size: (12.0, 1.6, 32.0), density: 0.45, height_falloff: 1.6, noise_strength: 0.9, wind: (0.3, 0.0, 0.2)),
```

- `shape` is a `Box` or an `Ellipsoid` of `size`, and the entity's transform moves, turns and scales it.
- `edge_fade` softens the edges; at 1 the fog fades all the way to the middle.
- `noise_strength` breaks the fog up into clouds of `noise_size` meters that move with `wind`.
- `emission` and `emission_intensity` make the fog glow by itself. It lights no surfaces; add a light for that.
- A negative `density` takes fog away, which keeps the inside of a house or a car clear.

The 64 volumes closest to the camera show.

[`examples/fog_test`](../../examples/fog_test) is a hall with all of this, where the V key switches between both kinds.

## How it works

The view is cut into 160 x 90 x 64 cells, thin close to the camera and thicker with distance. A compute shader finds the
fog and the light of every light with its shadow in each cell, mixed with the last frames, and a second one adds the cells
up along the view. Opaque and transparent materials, sprites, particles and the sky read that sum, so your own
[surface shaders](surface-shaders.md) get the fog when they call `shade`, and others can call `apply_fog`.

A thing thinner than a cell throws no clean shadow into the fog, and a light that is switched off takes a moment to leave
it. Shadows of the sun end where its shadow maps do, at 80 meters. The shaders are in
[`volumetric_fog.qw`](../../res/shaders/volumetric_fog.qw) and [`lib/fog.qw`](../../res/shaders/lib/fog.qw).
