# Examples

> **Stability:** Evolving

The [`examples/`](../../examples) folder holds small projects. Each one shows one feature area, with an on-screen panel
that explains its controls. Run any of them with:

```bash
mochi debug examples/<name>
```

Most examples use the same free camera (`scripts/free_cam.qw`): mouse to look, WASD to move, Space/C for up and down,
Shift to go faster, mouse wheel to change speed, Esc to release the cursor (press again to quit).

## By feature

| Example | Shows | Look at |
|---|---|---|
| [`khronos_test`](../../examples/khronos_test) | PBR materials on glTF sample models, image-based lighting, sky rotation, exposure | `materials/`, `models/toy_car.glb.meta.ron` |
| [`lights_test`](../../examples/lights_test) | Many point and spot lights (clustered Forward+), local shadows, light tweens | `scripts/pulse.qw`, `scripts/sweep.qw` |
| [`instancing_test`](../../examples/instancing_test) | Automatic GPU instancing of many identical meshes, shadows, SSAO | `scripts/hud.qw` |
| [`gi_test`](../../examples/gi_test) | Global illumination of each kind: a room lit by one lamp, a house in the sun with a moving light | `scenes/main.mscene.ron`, `scenes/house.mscene.ron` (`GlobalIllumination`, `VoxelGiVolume`) |
| [`fog_test`](../../examples/fog_test) | Volumetric fog: sun through windows, a lamp behind a turning fan, ground mist, glowing smoke, clear air around a ball | `scenes/main.mscene.ron` (`Fog`, `FogVolume`) |
| [`shader_test`](../../examples/shader_test) | Custom surface shaders and post effects, written in QW and as node graphs | `shaders/`, `post/` |
| [`post_fx_test`](../../examples/post_fx_test) | Anti-aliasing modes, motion blur, depth of field, frame generation; three scene variants | `scenes/*.mscene.ron` |
| [`gpu_particles_test`](../../examples/gpu_particles_test) | Many particles: fireworks with trails, rain that splashes, sparks that bounce down stairs, a swirl of 160000 | `scenes/main.mscene.ron` (`ParticleEmitter`) |
| [`sub_viewport_test`](../../examples/sub_viewport_test) | Cameras that draw into images: three monitors in a control room and a map in the HUD | `scenes/main.mscene.ron` (`SubViewport`), `materials/screen_hall.mmaterial.ron` |
| [`particles_test`](../../examples/particles_test) | HDR particles: bursts, fire, smoke, emission rate | `scripts/particle_control.qw` |
| [`sprite_test`](../../examples/sprite_test) | 2D: a ruined courtyard at night with an orthographic camera, pixel art lit by torches and the moon, a sprite sheet with animations, a tilemap with collisions that can be changed in the game, jumping and one-way platforms, normal maps, shadows, layers that pass by at their own speed, fog and particles | `scenes/main.mscene.ron`, `scripts/game.qw` |
| [`skinning_test`](../../examples/skinning_test) | GPU skinning, animation playback speed and restart | `models/`, `scenes/` |
| [`anim_graph_test`](../../examples/anim_graph_test) | Animation state machines: blend spaces, triggers, masked and additive layers, clip events | `anims/rusher.manimgraph.ron` |
| [`timeline_test`](../../examples/timeline_test) | A cutscene from one timeline: doors, a camera, a light and its color, sounds and events for a script | `anims/gate.mtimeline.ron`, `scripts/cutscene.qw` |
| [`physics_test`](../../examples/physics_test) | Rigid bodies and colliders, throwing bodies, a heavy stress scene | `scenes/` |
| [`physics_joints_test`](../../examples/physics_joints_test) | Spring, distance, fixed and revolute joints; kinematic moving platforms | `scripts/platform.qw` |
| [`character_test`](../../examples/character_test) | Kinematic character controller: slopes, steps, ground snapping; input actions with a gamepad | `mochi.ron` (`input`), `scripts/player.qw` |
| [`nav_test`](../../examples/nav_test) | Navmesh, crowd agents, moving obstacles, off-mesh links | `scripts/agent.qw`, `scripts/door.qw` |
| [`audio_test`](../../examples/audio_test) | 3D audio: attenuation curves, Doppler, buses and effects | `mochi.ron` (bus layout), `scripts/orbit.qw` |
| [`prefab_tween_test`](../../examples/prefab_tween_test) | Prefabs spawned at runtime and placed with overrides, every easing curve, chained tweens, scene switching | `prefabs/`, `scenes/arena.mscene.ron`, `scripts/tween_control.qw` |

## Physics backends

The physics examples are a good way to compare backends:

```bash
mochi debug examples/physics_joints_test --backend-phi jolt
```

Available backends are `baryon` (default), `jolt` and `physx`.

## More

Complete small games live in a separate repository: [MochiDemos](https://github.com/Jixoid/MochiDemos).
