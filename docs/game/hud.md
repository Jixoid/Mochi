# HUD

> **Stability:** Evolving

Scripts draw the HUD anew in every frame, from `update`. Positions and sizes are in pixels from the top left of the
window, whose size is `hud_w()` by `hud_h()`; what is drawn later is on top.

```qw
use mochi::*;
use std::fmt::{fixed, format};

impl Game: Script {
	fun update(&uniq self, me: Entity, dt: f32) {
		hud_write(24.0, 16.0, 34.0, Color::WHITE, format(("Score: ", self.score)).as_str(), shadow: true);
		hud_write(
			hud_w() - 24.0,
			16.0,
			34.0,
			Color::WHITE,
			format((fixed(self.left, 1), " s")).as_str(),
			align: Align::Right,
			font: "fonts/digits.ttf",
		);
	}
}
```

## Text

`hud_write(x, y, size, color, text)` writes in any language the font has letters for. Lines are parted with `\n`, and
the first one is below `y`. Three more things can be given by name:

| Name | What it does | Without it |
|---|---|---|
| `font` | A `.ttf` or `.otf` file of the project | The engine's font (DejaVu Sans) |
| `align` | `Align::Left`, `Center` or `Right`: which side of each line is at `x` | `Left` |
| `shadow` | A dark copy behind the text, for bright scenes | `false` |

`hud_write_size(size, text)` gives the width and height of a text, for a box behind it. A font that cannot be loaded is
reported once in the log, and the engine's takes its place.

`hud_text` and the functions like it draw blocky capitals on a grid of 8 by 8 pixels, for a retro look.

## Shapes and images

`hud_rect` fills a rectangle, `hud_outline` draws its border, and `hud_image` shows an image file of the project.

Fonts, and the images whose path stands in a script as a string, are packed with the game.
All functions are in [`crates/mochi_script/src/mochi.qw`](../../crates/mochi_script/src/mochi.qw).
