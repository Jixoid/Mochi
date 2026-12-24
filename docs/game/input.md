# Input

> **Stability:** Evolving

Scripts can ask for a key (`key_down(Key::W)`), but a game that also wants a gamepad, or lets the player choose the
keys, asks for **actions**. An action is a name in `mochi.ron` with everything that drives it:

```ron
ProjectConfig(
	// ...
	input: {
		"left": ["A", "Left", "Pad LeftStick Left"],
		"right": ["D", "Right", "Pad LeftStick Right"],
		"back": ["S", "Down", "Pad LeftStick Down"],
		"forward": ["W", "Up", "Pad LeftStick Up"],
		"jump": ["Space", "Pad South"],
		"fire": ["Mouse Left", "Pad R2"],
	},
)
```

In Studio, **Project Settings** has the same list under **Input Actions**.

```qw
let (side, ahead) = action_vector("left", "right", "back", "forward");
let step = (me.forward() * ahead + me.right() * side) * (speed * dt);
if action_pressed("jump") { jump(); }
```

| Function | Gives |
|---|---|
| `action_down(name)` | Whether the action is down |
| `action_pressed(name)`, `action_released(name)` | Whether it went down or up in this frame |
| `action_strength(name)` | How far it is pressed, from 0 to 1 |
| `action_axis(less, more)` | From -1 to 1 |
| `action_vector(left, right, down, up)` | Two axes, no longer than 1, so that walking diagonally is not faster |

A stick or trigger counts as down from the half of its way on. An action is down while any of its inputs is; a second
input does not press it again. A name that is no action is told once in the log. The functions are defined in
[`mochi.qw`](../../crates/mochi_script/src/mochi.qw).

## What can drive an action

| Written as | Input |
|---|---|
| `A`, `7`, `F1`, `Space`, `Enter`, `Escape`, `Tab`, `Backspace`, `Shift`, `Ctrl`, `Alt` | A key |
| `Left`, `Right`, `Up`, `Down` | An arrow key |
| `Mouse Left`, `Mouse Right`, `Mouse Middle`, `Mouse Back`, `Mouse Forward` | A mouse button |
| `Wheel Up`, `Wheel Down` | The mouse wheel, for one frame |
| `Pad South`, `Pad East`, `Pad West`, `Pad North` | The four buttons on the right of a gamepad; `South` is A on an Xbox pad and Cross on a PlayStation one |
| `Pad L1`, `Pad R1`, `Pad L2`, `Pad R2`, `Pad L3`, `Pad R3` | Shoulder buttons, triggers and pressed sticks |
| `Pad Up`, `Pad Down`, `Pad Left`, `Pad Right`, `Pad Select`, `Pad Start` | The directional pad and the middle buttons |
| `Pad LeftStick Up`, `Pad RightStick Left`, ... | One direction of a stick |

Case does not matter. All connected gamepads drive the same inputs. On Android there are no gamepads; the left half of
the screen presses W, A, S and D, and the right half moves the mouse.

## Other keys while the game runs

`bind_action` lets one more input drive an action and `clear_action` takes all of them away, both from the next frame
on. This gives a game its own page of key settings:

```qw
clear_action("jump");
if !bind_action("jump", "Ctrl") { log_warn("no such input"); }
```

The change lasts until the game ends and does not touch `mochi.ron`.
