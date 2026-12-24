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
	texture: "textures/knight.png",
	region: (0.0, 0.0, 32.0, 40.0),
	size: (2.0, 0.0),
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
them, whatever their layer. Particles are drawn over all sprites.

An orthographic camera shows what is far away in the same size and at the same speed as what is near. For depth, let a
script move the far layers along with the camera, as [`scripts/game.qw`](../../examples/sprite_test/scripts/game.qw) does.
The [`Fog`](../../crates/mochi_rendering/src/scene/settings.rs) setting fades sprites by their distance from the camera.

## Light

Lights change a sprite only if its entity has a `LitSprite` too. It is then lit like a 3D object, by the same lights, sky
and shadows.

```ron
"LitSprite": (
	normal_map: "textures/knight_n.png",
	surface_map: "textures/knight_s.png",
	emissive_map: "textures/knight_e.png",
	metallic: 0.7,
	tones: 6,
	cast_shadows: true,
),
```

- The maps have the same layout as the image of the sprite, so that `region` and flipping work for all of them.
- `normal_map` tells which way each pixel faces: red to the right, green up. Without one, `volume` lights the sprite as if
  its shape was round at the edges. Leave it at 0 for tiles that fill their part of the image.
- `surface_map` holds occlusion, roughness and metallic in red, green and blue. `emissive_map` is what glows in the dark.
- `tones` turns smooth light into steps, as if shaded by hand, and `dither` breaks up their edges. `palette` is an image
  of one row whose colors are the only ones that the sprite gets.
- With `filter: Nearest`, light and shadows have the pixels of the image.
- `cast_shadows` lets the image throw a shadow on the sprites and 3D objects behind it, from lights that cast shadows.

Place lights in front of the sprites, at a higher Z: a light in the plane of a sprite only touches its edges. The higher
the Z of the light, the wider and the more even is what it lights. Turn off texture compression for the maps of pixel art
and for palettes.

## Pixel art

- Set `filter: Nearest` on the sprite.
- Turn off texture compression, which mixes the colors of neighboring pixels, with a file next to the image, such as
  `knight.png.meta.ron`: `(compress: false)`.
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
