# 2D sprites

> **Stability:** Evolving

A 2D game is a scene like any other: sprites are entities with a `Sprite` component, seen by an orthographic camera. The
hierarchy, prefabs, scripts, tweens, particles and post effects work as they do in 3D, and both can be in one scene.
[`examples/sprite_test`](../../examples/sprite_test) shows all of this page.

## The camera

```ron
"Transform": (translation: (0.0, 0.0, 20.0)),
"Camera": (projection: Orthographic, ortho_height: 9.0, near: 0.1, far: 100.0),
```

Sprites lie on the XY plane, so the camera stands at a positive Z and looks along -Z, which it does without a rotation.
`ortho_height` is how many world units fit on the screen from the bottom to the top. `near` must be above 0.

## Sprites

```ron
"Sprite": (
	texture: "textures/hero.png",
	region: (0.0, 0.0, 16.0, 16.0),
	size: (1.5, 0.0),
	pivot: (0.5, 0.0),
	layer: 2,
	filter: Nearest,
),
```

- `region` is the part of the image to show, in pixels from its top left. Without it, the whole image is shown.
- `size` is in world units. If one side is 0, it follows from the shape of the image.
- `pivot` is the point of the sprite that is at the entity: `(0.5, 0.0)` is the middle of its bottom edge.
- `color` multiplies the image. It is linear, and values above 1 glow with bloom.
- Without a `texture`, the sprite is a rectangle of its `color`.

All fields are in [`crates/mochi_rendering/src/scene/sprite.rs`](../../crates/mochi_rendering/src/scene/sprite.rs).

## What is in front

Sprites are drawn by `layer`, then by `order`, then from the farthest to the nearest. 3D objects hide the sprites behind
them, whatever their layer. Particles are drawn over all sprites. Lights do not change sprites.

## Pixel art

- Set `filter: Nearest` on the sprite.
- Turn off texture compression, which mixes the colors of neighboring pixels, with a file next to the image, such as
  `hero.png.meta.ron`: `(compress: false)`.
- Leave anti-aliasing off. TAA and FSR blur the pixels.
- Turn off tonemapping to keep the colors of the image: `tonemapper` 4 of the
  [tonemap effect](post-effects.md). Bloom still works.

```ron
"Sky": (mode: SolidColor),
"PostProcess": (
	effects: [
		(effect: "engine://post/bloom.mpost.ron"),
		(effect: "engine://post/tonemap.mpost.ron", params: [(name: "tonemapper", value: (4.0, 0.0, 0.0, 0.0))]),
	],
),
```

With `SolidColor`, the background is the `clear_color` of the camera.

## Scripts

```qw
// The second of four pictures, 16 pixels wide, looking to the left.
me.set_sprite_region(16.0, 0.0, 16.0, 16.0);
me.set_sprite_flip(true, false);
me.tween_color("sprite_color", Color::rgba(1.0, 1.0, 1.0, 0.0), 0.5, "OutQuad");

let (x, y) = mouse_pos();
if let Some(at) = screen_to_world(x, y, 0.0) { me.set_pos(at); }
```

`screen_to_world` gives the point of the plane at a Z that the camera shows there, and `screen_ray` the ray for a
`raycast`. All functions are in [`crates/mochi_script/src/mochi.qw`](../../crates/mochi_script/src/mochi.qw).
