# Global illumination

> **Stability:** Evolving

Without it, a surface that no lamp reaches gets only the scene's `Sky` and `AmbientLight`. With the
`GlobalIllumination` setting, the lit surfaces around it light it too: a red wall tints the floor, a flashlight on the
ground brightens the ceiling, and glowing materials shine on what is next to them.

It is a component of the scene's `Environment` entity and is off unless a scene switches it on:

```ron
"GlobalIllumination": (enabled: true, intensity: 1.0, radius: 6.0),
```

| Field | Meaning |
|---|---|
| `intensity` | 1 is as bright as the surfaces are |
| `radius` | How far light goes, in meters. A smaller one is more exact near by |

A script sets the same with `set_global_illumination(enabled, intensity, radius)`.
[`examples/gi_test`](../../examples/gi_test) is a room with one lamp, where the I key switches the effect. Lower the
`AmbientLight` and the `ibl_intensity` of the `Sky` in rooms that the sky does not reach: they light every corner evenly
and hide the effect.

## How it works

Each frame sends a few rays from every second pixel through the depth buffer. Where a ray meets a surface, its light is
read from the last frame, which has indirect light already, so light goes on over any number of surfaces. The result is
mixed with the last frames, blurred along surfaces and added by `shade` of the
[engine's lighting](surface-shaders.md), so your own surface shaders get it when they call `shade`. Transparent
materials do not.

Only what is on the screen gives light. A lamp's pool of light that leaves the picture takes its indirect light with
it, and the light follows a change (a lamp that is switched off) over about half a second. The shaders are
[`gi.frag.qw`](../../res/shaders/gi.frag.qw) and [`gi_blur.frag.qw`](../../res/shaders/gi_blur.frag.qw).
