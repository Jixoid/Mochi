# 2D sprites

> **Stability:** Evolving

A 2D game is a scene like any other: sprites are entities with a `Sprite` component, seen by an orthographic camera. The
hierarchy, prefabs, scripts, tweens, particles and post effects work as they do in 3D, and both can be in one scene.
[`examples/sprite_test`](../../examples/sprite_test) shows all of this page.
Mochi Studio draws the images, cuts the sheets and paints the tilemaps: see [Mochi Studio](studio.md#editors-for-files).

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

## Sprite sheets

A sprite sheet is a `.msprite.ron` file that names the animations in an image:

```ron
SpriteSheet(
	texture: "textures/knight.png",
	normal_map: "textures/knight_n.png",
	grid: (cell: (32, 40)),
	clips: [
		(name: "idle", frames: [0, 1, 2, 3], fps: 3.0),
		(
			name: "attack",
			frames: [6, 7, 8, 8],
			fps: 12.0,
			looping: false,
			points: {"hand": [(26, 21), (28, 18), (30, 24), (30, 24)]},
			events: {"hit": [2]},
		),
	],
)
```

The `SpriteAnimator` plays it on the `Sprite` of the same entity:

```ron
"Sprite": (size: (2.0, 0.0), pivot: (0.5, 0.0), filter: Nearest),
"SpriteAnimator": (sheet: "sprites/knight.msprite.ron", clip: "idle"),
```

- The sheet decides the image and the region of the sprite, and the maps of its [`LitSprite`](#light) if the sheet has
  them. Everything else stays with the components.
- `frames` are cells of the grid, counted from 0 at the top left, row by row. A frame that is named twice is shown twice
  as long. `margin` and `spacing` of the grid leave out pixels around and between the cells.
- For images without a grid, name parts in `regions`, such as `{"sword": (64, 0, 24, 8)}`, and use `regions` instead of
  `frames` in the clip.
- `points` are pixels from the top left of the frame, one for each frame or one for the whole clip. Scripts use them to
  put something into a hand, or to start a shot at the end of a gun.
- `events` name frames of the clip, counted from 0 in the clip, for footsteps or hits.

`mochi compile` reports frames outside the image and wrong names. The format is in
[`crates/mochi_files/src/msprite.rs`](../../crates/mochi_files/src/msprite.rs).

## Tilemaps

A tilemap is a `.mtilemap.ron` file with one layer of tiles from the grid of a sprite sheet. Each word is a cell: `.` is
empty, and a number is a cell of the sheet's grid. `x` and `y` after the number flip the tile, `r` turns it clockwise.

```ron
Tilemap(
	sheet: "sprites/tiles.msprite.ron",
	rows: [
		".  .  11x 10 10 11",
		".  .  .   .  .  . ",
		"0  1  1   2  0  1 ",
	],
)
```

The entity has a `Sprite` too, whose `size` is that of one tile and whose `pivot` is a point of the whole map:

```ron
"Sprite": (size: (1.0, 0.0), pivot: (0.5, 0.0), layer: -25, filter: Nearest),
"Tilemap": (map: "maps/courtyard.mtilemap.ron"),
"TilemapCollider": (),
"LitSprite": (roughness: 0.45, cast_shadows: true),
```

- For more layers, use more entities. A map is drawn as one sprite, so its size hardly matters for speed.
- `flip_x` and `flip_y` of the sprite do nothing.
- Leave `volume` of the `LitSprite` at 0. The normal map comes from the sheet.
- Isometric and hexagonal maps are not supported.

`TilemapCollider` makes the map solid. The sheet says which part of a tile is, in pixels from its top left:

```ron
tiles: {
	0: (shape: Full),
	9: (shape: Polygon([(0, 16), (16, 0), (16, 16)])),
	10: (shape: Box((0, 0, 16, 5)), tags: ["wood"]),
},
```

A `Polygon` has to be convex. Tiles that are not listed are only an image. Boxes that touch are joined, so that nothing
gets caught between two tiles. Like other colliders, those of a map ignore the scale of its entity; change the `size` of
the sprite instead. Let 2D bodies move and turn only in the plane: see
[`prefabs/urn.mprefab.ron`](../../examples/sprite_test/prefabs/urn.mprefab.ron).

With `one_way: true`, characters jump through the tile from below and stand on it. Other bodies collide with it from
every side. One-way tiles are on collision layer 31 only, so a `raycast` mask needs that bit to hit them. The box,
sphere, capsule and cylinder colliders have the same `one_way` field, for platforms that are not part of a map.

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

## Walking and jumping

Give the character an entity with a `CharacterController` whose `lock_z` is on, and move it with a `Platformer`:

```qw
pub struct Player {
	motion: Platformer = Platformer::DEFAULT;
}

impl Player: Script {
	fun start(&uniq self, me: Entity) { self.motion.jump_height = 3.0; }

	fun update(&uniq self, me: Entity, dt: f32) {
		let walk = key_axis(Key::A, Key::D);
		self.motion.step(me, walk, key_pressed(Key::Space), key_down(Key::Space), key_down(Key::S), dt);
		if self.motion.landed { play_sound("audio/land.ogg", 1.0); }
	}
}
```

It has the parts that make a jump feel good: the jump is as high as `jump_height` says, shorter if the button is let go
early, and it still happens if the button was pressed just before landing (`buffer_time`) or just after an edge
(`edge_time`). `air_jumps` allows more jumps in the air. Jump with `down` held falls through a one-way platform; without
a `Platformer`, `cc_drop_down` does that. All fields are in [`mochi.qw`](../../crates/mochi_script/src/mochi.qw).

The origin of the character is its middle, that of a sprite is usually at the feet. Make the sprite a child, or let the
script move it, as [`sprite_test`](../../examples/sprite_test/scripts/game.qw) does.

For bodies that the simulation moves, lock `RigidBody` axes: `lock_translation: (z: true)` and
`lock_rotation: (x: true, y: true)`.

## Scripts

```qw
me.play_sprite("walk");
me.set_sprite_flip(true, false);
if me.sprite_event("step") { play_sound("audio/step.ogg", 1.0); }
if let Some(hand) = me.sprite_point("hand") { lantern.set_pos(hand); }

// Without a sprite sheet: the second of the pictures in a row, 16 pixels wide.
me.set_sprite_region(16.0, 0.0, 16.0, 16.0);
me.tween_color("sprite_color", Color::rgba(1.0, 1.0, 1.0, 0.0), 0.5, "OutQuad");

let (x, y) = mouse_pos();
if let Some(at) = screen_to_world(x, y, 0.0) { me.set_pos(at); }
```

`play_sprite` goes on with a clip that already plays, so it can be called in every update; `replay_sprite` begins it
again. `sprite_finished` tells when a clip that does not loop is over. `sprite_point` is in the world and follows the
flipping of the sprite.

Scripts count the cells of a tilemap from 0 at the top left, and can change them. Light, shadows and collisions follow;
the file does not change.

```qw
if let Some(cell) = map.cell_at(me.pos()) {
	let (x, y) = cell;
	if map.tile_is(x, y + 1, "wood") { play_sound("audio/creak.ogg", 1.0); }
	map.set_tile(x, y, -1);
}
```

`screen_to_world` gives the point of the plane at a Z that the camera shows there, and `screen_ray` the ray for a
`raycast`. All functions are in [`crates/mochi_script/src/mochi.qw`](../../crates/mochi_script/src/mochi.qw).
