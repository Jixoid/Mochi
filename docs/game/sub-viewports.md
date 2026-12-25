# Sub viewports

> **Stability:** Evolving

A `SubViewport` lets a camera draw into an image instead of the window: a monitor in the scene, a map in the corner, a
photo of an item for the inventory. Put it on the entity of the `Camera` and give it a name:

```ron
"Camera": (fov_deg: 55.0),
"SubViewport": (name: "hall", width: 768, height: 432),
```

In Studio, **Create > Sub Viewport** makes such an entity. All fields with their defaults are in
[`sub_viewport.rs`](../../crates/mochi_rendering/src/scene/sub_viewport.rs).

## Showing the image

`view://` and the name go wherever the path of a texture does:

- **Materials**, also in the slots for roughness or emission. A screen that shines has black as `base_color`:

  ```ron
  (
  	base_color: (0.0, 0.0, 0.0, 1.0),
  	emissive: (1.0, 1.0, 1.0),
  	emissive_texture: Some("view://hall"),
  )
  ```

- **Sprites** and **particles**.
- The **HUD**, from a script: `hud_image("view://map", 16.0, 330.0, 200.0, 200.0, Color::WHITE);`

A sprite sheet can't use one, because its frames are cut when the project is compiled. The image is black until its
camera has drawn for the first time. It holds what the window would show, after
tone mapping, so nothing in it is brighter than 1.

A camera may see its own image. It then shows the one of the frame before.

## When it draws

Each image is a whole frame for the graphics card, so the size matters, and so does how often it draws:

| `update` | |
|---|---|
| `Always` | Every frame, or every n-th with `every: n`. |
| `Once` | Until anti-aliasing and exposure have settled, which takes 24 frames. Then again after `redraw_view`, or when a scene is loaded. While you edit in Studio, after every change. |
| `Never` | Keeps the image as it is. |

Scripts switch with `set_view_update(ViewUpdate::Never)` and ask for a new image with `redraw_view()`. A camera with
`is_active: false`, or on an entity that is inactive, does not draw either. The GPU profiler of Studio lists the time of all
of them as "sub viewports".

A scene draws at most 8 sub viewports. If there are more, the first ones by name count.

## What a view has of its own

Every view has its own anti-aliasing, exposure, screen-space effects and volumetric fog, with the settings of the
scene's `Environment`. The grids of the [global illumination](global-illumination.md) lie around the camera of the
window: a view far away from it gets no light from them. The HUD, frame generation and the debug lines are only in the
window. With FSR on, views use TAA at their full size.

[`examples/sub_viewport_test`](../../examples/sub_viewport_test) has three monitors that update in different ways and a map
in the HUD.
