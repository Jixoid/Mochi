# Global illumination

> **Stability:** Evolving

Without it, a surface that no lamp reaches gets only the scene's `Sky` and `AmbientLight`. With the
`GlobalIllumination` setting, the lit surfaces around it light it too: a red wall tints the floor, a flashlight on the
ground brightens the ceiling, sunlight that falls through a door fills the room, and glowing materials shine on what is
next to them. Nothing is baked: lamps, the sun and objects may move.

It is a component of the scene's `Environment` entity and is off unless a scene switches it on:

```ron
"GlobalIllumination": (mode: Sdf, intensity: 1.0),
```

## Modes

| Mode | Light comes from | Use it for |
|---|---|---|
| `Off` | Nothing | |
| `ScreenSpace` | Surfaces that are in the picture | Slow graphics cards, scenes seen from the side or from above |
| `Voxel` | Everything in one `VoxelGiVolume` | Rooms and small levels: even light, soft reflections |
| `Sdf` | Everything around the camera | Worlds of any size, inside and outside |

`Voxel` and `Sdf` also find out how much of the sky a surface sees, so a closed room is dark without its lamps, and
smooth surfaces reflect the room around them instead of the sky. On top of that they use what is in the picture, for
detail that is finer than their cells. They cost several times as much as `ScreenSpace`.

| Field | Meaning |
|---|---|
| `intensity` | 1 is as bright as the surfaces are |
| `radius` | How far away rays look for surfaces in the picture, in meters. A smaller one is more exact near by |
| `cell_size` | `Sdf`: the size of the finest cells in meters. The cells reach 256 times as far from the camera |
| `reflections` | `Voxel` and `Sdf`: smooth surfaces reflect the world around them |
| `show_cells` | `Voxel` and `Sdf`: shows the cells and their light, to see what the effect sees |

A script calls `set_global_illumination(Gi::Sdf, intensity, radius)`.

### The volume of `Voxel`

An entity with a `VoxelGiVolume` is the box that has the cells. In Studio it is **Voxel GI Volume** in the Create menu.

```ron
"VoxelGiVolume": (size: (14.0, 5.0, 14.0), resolution: 96),
```

`resolution` is the number of cells along the longest side, up to 160. The box stays along the axes of the world when its
entity turns. With more than one volume, the one nearest to the camera counts. Surfaces outside of it get the light of
the sky.

## Building levels for it

- Make walls at least as thick as a cell (`cell_size`, or the size of the volume divided by its `resolution`). Light
  leaks through thinner ones. `show_cells` shows how a level looks to the effect.
- Build a level from many meshes instead of one. Each mesh has one mean color in the cells, and a distance field of at
  most 40 cells along its longest side.
- A mesh takes part if it casts shadows. Switch `cast_shadows` off for the glass of a lamp that has a `PointLight` in it.
- Transparent meshes and meshes with a skeleton get light but give none to what is outside of the picture.
- Lower the `AmbientLight` in rooms when the mode is `ScreenSpace`: it lights every corner evenly and hides the effect.

[`examples/gi_test`](../../examples/gi_test) has a room with one lamp and a house in the sun. The I key goes through the
modes.

## How it works

**Distance fields.** Importing a model computes a small grid with the distance to its surface
([`sdf.rs`](../../crates/mochi_files/src/sdf.rs)), which is stored in the cooked mesh. Boxes, spheres and other built
shapes get theirs from a formula.

**Cells.** On the GPU the distance fields of all the meshes are put into 3D grids, with the color and the emitted light of
the nearest mesh. `Sdf` has four grids of 64x64x64 cells around the camera, each with cells twice as large as the last.
A frame renews one of them, the near ones more often, and only looks at the meshes again when something in the grid has
changed. `Voxel` has one grid for its volume.

**Light in the cells.** Each cell at a surface gets the light of the sun, the lamps and the light that comes from other
surfaces. Shadows are traced through the grid, so they do not need shadow maps. In `Sdf`, a grid of probes collects the
light that goes on from surface to surface; in `Voxel`, wide cones do.

**Light on the picture.** Every second pixel sends a ray through the depth buffer and, where that meets nothing, through
the grids: `Sdf` steps from surface to surface with the distances, `Voxel` follows a cone through copies of the light with
larger and larger cells. The result is mixed with the last frames and blurred along surfaces. `shade` of the
[engine's lighting](surface-shaders.md) adds it, so your own surface shaders get it when they call `shade`. Transparent
surfaces, lit sprites and, with `Sdf`, volumetric fog read the light from the probes or cones directly.

Light follows a change (a lamp that is switched off) over about half a second. With `ScreenSpace`, a lamp's pool of light
that leaves the picture takes its indirect light with it.

The shaders are in [`gi.qw`](../../res/shaders/gi.qw), [`world_gi.qw`](../../res/shaders/world_gi.qw) and
[`lib/world_gi.qw`](../../res/shaders/lib/world_gi.qw), the CPU side in
[`world_gi.rs`](../../crates/mochi_rendering/src/world_gi.rs).
