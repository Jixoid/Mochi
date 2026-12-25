# Timelines

> **Stability:** Evolving

A timeline changes fields of entities over time: a door that opens, a camera that moves through a scene, a light that
gets warmer. It also plays sounds and tells scripts about named moments. One timeline can move many entities, so a whole
cutscene can be one file. [`examples/timeline_test`](../../examples/timeline_test) shows all of this page.

For movement that a script starts with values it has worked out, a tween is simpler. For characters with a skeleton, use
an animation graph.

## Playing one

Add a `TimelinePlayer` to an entity:

```ron
"TimelinePlayer": (timeline: "anims/gate.mtimeline.ron", mode: Once),
```

`mode` is `Once`, `Loop` or `PingPong`. With `autoplay: false` it waits for a script. All fields are in
[`crates/mochi_animation/src/timeline.rs`](../../crates/mochi_animation/src/timeline.rs).

## The file

```ron
Timeline(
	duration: 8.0,
	tracks: [
		(
			target: "LeftDoor",
			component: "Transform",
			field: "rotation",
			keys: [
				(time: 2.5, value: Vec3(0.0, 0.0, 0.0), ease: Curve(0.55, 0.0, 0.25, 1.0)),
				(time: 5.5, value: Vec3(0.0, 96.0, 0.0)),
			],
		),
		(
			target: "Relic/Crown",
			component: "Active",
			keys: [(time: 0.0, value: Bool(false)), (time: 5.8, value: Bool(true))],
		),
	],
	events: [(time: 2.5, name: "opens")],
	sounds: [(time: 2.5, path: "audio/stone.wav", volume: 0.8)],
)
```

- `target` finds an entity by name, from the player down: `Relic/Crown` is the child `Crown` of its child `Relic`. Empty
  is the player itself. With a `/` in front, the names start at the top of the scene. Names have to be unique among the
  children of one entity.
- `component` and `field` name what changes. Numbers, vectors, colors, switches, texts, files and simple choices can
  have keys; lists cannot. `Active` turns the entity on and off and has no field.
- Rotations are degrees around X, Y and Z, so a turn of 720 degrees is possible.
- `ease` is the way to the next key: `Linear`, `Hold` (stays until the next key), `Ease("InOutSine")` with the name of an
  easing curve, or `Curve(x1, y1, x2, y2)` with the two handles of a curve. Texts and switches change at their key.

Before the first key a track holds the value of that key, and after the last key the value of the last one. All parts of
the format are in [`crates/mochi_files/src/mtimeline.rs`](../../crates/mochi_files/src/mtimeline.rs).

## From scripts

```rust
me.play_timeline();                                  // from the start
me.play_timeline_file("anims/ending.mtimeline.ron");
me.pause_timeline(true);
me.seek_timeline(2.5);
if me.timeline_event("opens") { ... }                // true in one update
if me.timeline_finished() { ... }
```

A jump with `seek_timeline` fires no events and plays no sounds. The functions are in
[`mochi.qw`](../../crates/mochi_script/src/mochi.qw).

Timelines run after the `update` of scripts. A track writes its field in every frame while the timeline plays, so what a
script gives the same field is lost at that time. A script hears about an event in its next `update`.

## In Mochi Studio

A double click on a `.mtimeline.ron` file opens it below the scene, and the viewport shows the scene as it is at the
playhead. The scene file itself does not change. If nothing in the scene plays the timeline yet, select an entity and
press **Play It on the Selected Entity**.

- **Record** turns edits into keys. Move the playhead, then move an entity with the gizmo or change a field in the
  Inspector: the timeline gets a key there. A new track also gets a key at 0 with the value from before.
- **+ Track** adds a track for a field of the selected entity, **+ Key** a key at the playhead.
- Drag keys to move them. A drag beside the keys selects many; Shift and Ctrl add to the selection. Right click or
  Delete removes them, and Ctrl+C and Ctrl+V copy them to the playhead. A click beside the keys moves the playhead.
- The fields at the right change the value of a key and the way to the next one. `Curve` has handles to drag.
- Double click in the rows **Events** and **Sounds** to add one.

While Record is off, fields that the timeline moves cannot be edited in the scene. Sounds are not heard in this preview;
press Play to hear them.
