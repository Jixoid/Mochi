# Particles

> **Stability:** Evolving

An entity with a `ParticleEmitter` throws out particles: sparks, smoke, rain, fireworks. The graphics card moves, sorts
and draws them, so an emitter may have hundreds of thousands. All fields with their defaults are in
[`emitter.rs`](../../crates/mochi_rendering/src/scene/emitter.rs).

```ron
"ParticleEmitter": (spawn_rate: 350.0, lifetime: (1.5, 2.8), speed: (1.5, 4.0), gravity_scale: 1.0, collision: Bounce),
```

Particles start on a disc of `emit_radius` and fly along the entity's Y axis, up to `spread_angle_deg` away from it.
`spawn_rate` is a steady stream, `burst_count` comes at the start of each `duration`. No more than `max_particles` live at
once: up to 1048576, or 65536 with trails. With `world_space` they stay behind when the emitter moves; without it they
come along.

Scripts start and stop emitters with `particle_play`, `particle_stop` and `particle_burst`, and a
[timeline](timelines.md) can move every field.

## Turbulence

`turbulence` lets swirls in the air push the particles, in meters per second squared. `turbulence_size` is how large the
swirls are. Some `drag` keeps the particles from getting faster and faster.

## Collision

With `collision` particles `Bounce` off surfaces or `Die` there. `bounciness` and `friction` say how much speed is left.
There are two ways to find surfaces, and both work at the same time:

- The surfaces that the camera sees. This is exact and also covers characters, but a particle behind something or outside
  of the image falls through.
- The grids of the [global illumination](global-illumination.md) in mode `Sdf` or `Voxel`, which know what the camera does
  not see. They have no skinned meshes, and cells of `cell_size`: a wall thinner than a cell feels thicker than it is.

A particle counts as a ball half as wide as its image, as the edge is soft.

## Trails

`trail_time` shows the last seconds of a particle's way as a ribbon that gets thinner towards its end. `trail_points` is how
finely it bends, `trail_width` how wide it is next to the particle. Trails have the color of the particle and no texture.

## Emitters that react to others

An emitter on a child entity can wait for the particles of its parent's emitter:

| `emit_on` | The child emits `burst_count` particles |
|---|---|
| `Time` | when its own `duration` and `spawn_rate` say so |
| `ParentDeath` | where a particle of the parent dies: a rocket that bursts |
| `ParentCollision` | where a particle of the parent meets a surface, away from the surface: a drop of rain that splashes |

`inherit_velocity` is the part of the parent particle's speed that goes on. A child can have children too. When there are
more than `max_particles`, the new ones take the place of the oldest. Only the graphics card knows how many there are, so
`particle_count` is 0 for such an emitter.

[`examples/gpu_particles_test`](../../examples/gpu_particles_test) has all of this, and the keys 1 to 5 switch its emitters.

## How it works

The emitter decides on the CPU when each particle starts and dies, and gives it a place in a buffer. Every frame a compute
shader moves what is in the buffer, starts the new ones and lists what the camera sees. `AlphaBlend` particles and pieces of
trails of all emitters are sorted together, from back to front. A particle that dies on a surface keeps its place
until its `lifetime` is over, and `particle_count` still counts it. The shaders are in
[`particle_sim.qw`](../../res/shaders/particle_sim.qw) and [`particle.qw`](../../res/shaders/particle.qw).
