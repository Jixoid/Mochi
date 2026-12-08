#!/usr/bin/env python3
"""
Multi-platform icon generator for Mochi (logo.png).

Generates ready-to-use icons adhering to platform transparency, safe-zone,
format, and size requirements:
  - iOS (AppIcon.appiconset + Contents.json, strict RGB / no alpha)
  - Android (Play Store 512px + mipmap legacy, round, and adaptive foreground/background)
  - macOS (AppIcon.icns + AppIcon.iconset, Big Sur+ squircle style with shadow)
  - Windows (multi-res app.ico + MSIX/Store PNGs)
  - Linux (Freedesktop hicolor 16px..512px RGBA)
  - Web / PWA (favicon.ico, favicons, apple-touch-icon RGB, maskable RGB, OG image, manifest)
"""

import argparse
import json
import struct
from io import BytesIO
from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter


DEFAULT_BG = "#FFF8F4"  # Soft warm cream that harmonizes with Mochi's pastel palette


def parse_hex_color(hex_str: str) -> tuple[int, int, int]:
    hex_str = hex_str.lstrip("#")
    if len(hex_str) != 6:
        raise ValueError(f"Invalid hex color: {hex_str}")
    return (int(hex_str[0:2], 16), int(hex_str[2:4], 16), int(hex_str[4:6], 16))


def resize_hq(img: Image.Image, size: tuple[int, int]) -> Image.Image:
    return img.resize(size, Image.Resampling.LANCZOS)


def place_on_canvas(
    src: Image.Image,
    canvas_size: tuple[int, int],
    scale: float = 1.0,
    bg_color: tuple[int, int, int] | None = None,
) -> Image.Image:
    """
    Place RGBA src centered onto a canvas of canvas_size.
    If bg_color is provided, returns strict RGB (no alpha channel).
    If bg_color is None, returns RGBA (transparent background).
    """
    cw, ch = canvas_size
    side = min(cw, ch)
    target = max(1, round(side * scale))
    resized = resize_hq(src, (target, target))

    offset = ((cw - target) // 2, (ch - target) // 2)

    if bg_color is not None:
        base = Image.new("RGBA", (cw, ch), (*bg_color, 255))
        base.alpha_composite(resized, offset)
        return base.convert("RGB")
    else:
        base = Image.new("RGBA", (cw, ch), (0, 0, 0, 0))
        base.alpha_composite(resized, offset)
        return base


def make_rounded_mask(size: int, radius: int, supersample: int = 4) -> Image.Image:
    big = size * supersample
    mask = Image.new("L", (big, big), 0)
    draw = ImageDraw.Draw(mask)
    draw.rounded_rectangle((0, 0, big - 1, big - 1), radius=radius * supersample, fill=255)
    return mask.resize((size, size), Image.Resampling.LANCZOS)


def make_circle_mask(size: int, supersample: int = 4) -> Image.Image:
    big = size * supersample
    mask = Image.new("L", (big, big), 0)
    draw = ImageDraw.Draw(mask)
    draw.ellipse((0, 0, big - 1, big - 1), fill=255)
    return mask.resize((size, size), Image.Resampling.LANCZOS)


def make_macos_master(src: Image.Image, bg_color: tuple[int, int, int]) -> Image.Image:
    """
    Create a 1024x1024 macOS Big Sur+ style icon:
    824x824 rounded square centered with soft drop shadow on transparent 1024x1024 canvas.
    """
    canvas_size = 1024
    tile_size = 824
    margin = (canvas_size - tile_size) // 2
    radius = 185

    # Tile with opaque background + logo
    tile_rgb = place_on_canvas(src, (tile_size, tile_size), scale=0.92, bg_color=bg_color)
    tile_rgba = tile_rgb.convert("RGBA")
    mask = make_rounded_mask(tile_size, radius)
    tile_rgba.putalpha(mask)

    # Subtle drop shadow
    shadow_layer = Image.new("RGBA", (canvas_size, canvas_size), (0, 0, 0, 0))
    shadow_shape = Image.new("RGBA", (tile_size, tile_size), (0, 0, 0, 72))
    shadow_shape.putalpha(mask.point(lambda p: int(p * 0.28)))
    shadow_layer.paste(shadow_shape, (margin, margin + 12))
    shadow_layer = shadow_layer.filter(ImageFilter.GaussianBlur(radius=18))

    out = Image.new("RGBA", (canvas_size, canvas_size), (0, 0, 0, 0))
    out.alpha_composite(shadow_layer)
    out.alpha_composite(tile_rgba, (margin, margin))
    return out


def save_icns(master_1024: Image.Image, out_path: Path) -> None:
    """
    Build a standard macOS .icns file containing PNG-encoded chunks for all modern sizes.
    """
    # Standard modern ICNS OSType chunks (all accept embedded PNG data on macOS 10.7+)
    chunks_spec = [
        (b"icp4", 16),
        (b"icp5", 32),
        (b"icp6", 64),
        (b"ic07", 128),
        (b"ic08", 256),
        (b"ic09", 512),
        (b"ic10", 1024),
        (b"ic11", 32),   # 16x16@2x
        (b"ic12", 64),   # 32x32@2x
        (b"ic13", 256),  # 128x128@2x
        (b"ic14", 512),  # 256x256@2x
    ]

    cache: dict[int, bytes] = {}
    body = bytearray()

    for ostype, px in chunks_spec:
        if px not in cache:
            im = master_1024 if px == 1024 else resize_hq(master_1024, (px, px))
            buf = BytesIO()
            im.save(buf, format="PNG", optimize=True)
            cache[px] = buf.getvalue()
        png_bytes = cache[px]
        chunk_len = 8 + len(png_bytes)
        body.extend(ostype)
        body.extend(struct.pack(">I", chunk_len))
        body.extend(png_bytes)

    total_len = 8 + len(body)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    with open(out_path, "wb") as f:
        f.write(b"icns")
        f.write(struct.pack(">I", total_len))
        f.write(body)


def save_ico(src: Image.Image, out_path: Path, sizes: list[int]) -> None:
    out_path.parent.mkdir(parents=True, exist_ok=True)
    # Save largest first and pass sizes so Pillow embeds crisp resized PNG/BMP frames
    max_s = max(sizes)
    base = resize_hq(src, (max_s, max_s))
    base.save(
        out_path,
        format="ICO",
        sizes=[(s, s) for s in sorted(sizes)],
    )


def generate_ios(src: Image.Image, out_dir: Path, bg_color: tuple[int, int, int]) -> None:
    appiconset = out_dir / "ios" / "AppIcon.appiconset"
    appiconset.mkdir(parents=True, exist_ok=True)

    # Strict RGB (no alpha channel) master at 1024x1024
    master_rgb = place_on_canvas(src, (1024, 1024), scale=0.94, bg_color=bg_color)

    specs = [
        # iPhone
        ("iphone", "20x20", "2x", 40, "icon-20@2x.png"),
        ("iphone", "20x20", "3x", 60, "icon-20@3x.png"),
        ("iphone", "29x29", "2x", 58, "icon-29@2x.png"),
        ("iphone", "29x29", "3x", 87, "icon-29@3x.png"),
        ("iphone", "40x40", "2x", 80, "icon-40@2x.png"),
        ("iphone", "40x40", "3x", 120, "icon-40@3x.png"),
        ("iphone", "60x60", "2x", 120, "icon-60@2x.png"),
        ("iphone", "60x60", "3x", 180, "icon-60@3x.png"),
        # iPad
        ("ipad", "20x20", "1x", 20, "icon-20@1x.png"),
        ("ipad", "20x20", "2x", 40, "icon-20@2x.png"),
        ("ipad", "29x29", "1x", 29, "icon-29@1x.png"),
        ("ipad", "29x29", "2x", 58, "icon-29@2x.png"),
        ("ipad", "40x40", "1x", 40, "icon-40@1x.png"),
        ("ipad", "40x40", "2x", 80, "icon-40@2x.png"),
        ("ipad", "76x76", "1x", 76, "icon-76@1x.png"),
        ("ipad", "76x76", "2x", 152, "icon-76@2x.png"),
        ("ipad", "83.5x83.5", "2x", 167, "icon-83.5@2x.png"),
        # App Store Marketing
        ("ios-marketing", "1024x1024", "1x", 1024, "icon-1024.png"),
    ]

    saved_files: set[str] = set()
    images_json = []

    for idiom, pt_size, scale, px, filename in specs:
        if filename not in saved_files:
            im = master_rgb if px == 1024 else resize_hq(master_rgb, (px, px))
            im.save(appiconset / filename, format="PNG", optimize=True)
            saved_files.add(filename)
        images_json.append({
            "filename": filename,
            "idiom": idiom,
            "scale": scale,
            "size": pt_size,
        })

    contents = {
        "images": images_json,
        "info": {"author": "mochi-icon-generator", "version": 1},
    }
    (appiconset / "Contents.json").write_text(
        json.dumps(contents, indent=2) + "\n", encoding="utf-8"
    )


def generate_android(src: Image.Image, out_dir: Path, bg_color: tuple[int, int, int]) -> None:
    android_dir = out_dir / "android"
    android_dir.mkdir(parents=True, exist_ok=True)

    # Google Play Store 512x512 (opaque RGB so Play Store mask renders cleanly, <1024 KB)
    playstore = place_on_canvas(src, (512, 512), scale=0.92, bg_color=bg_color)
    playstore.save(android_dir / "playstore-icon-512.png", format="PNG", optimize=True)

    # Master images for crisp downscaling
    legacy_master_rgb = place_on_canvas(src, (512, 512), scale=0.90, bg_color=bg_color).convert("RGBA")
    legacy_master_rgb.putalpha(make_rounded_mask(512, 102))

    round_master_rgb = place_on_canvas(src, (512, 512), scale=0.82, bg_color=bg_color).convert("RGBA")
    round_master_rgb.putalpha(make_circle_mask(512))

    # Adaptive foreground: logo scaled inside the 66% safe zone (0.70 * ~0.85 content = ~60%)
    fg_master = place_on_canvas(src, (432, 432), scale=0.70, bg_color=None)
    bg_master = Image.new("RGB", (432, 432), bg_color)

    densities = [
        ("mipmap-mdpi", 48, 108),
        ("mipmap-hdpi", 72, 162),
        ("mipmap-xhdpi", 96, 216),
        ("mipmap-xxhdpi", 144, 324),
        ("mipmap-xxxhdpi", 192, 432),
    ]

    for folder, legacy_px, adaptive_px in densities:
        d = android_dir / folder
        d.mkdir(parents=True, exist_ok=True)

        resize_hq(legacy_master_rgb, (legacy_px, legacy_px)).save(
            d / "ic_launcher.png", format="PNG", optimize=True
        )
        resize_hq(round_master_rgb, (legacy_px, legacy_px)).save(
            d / "ic_launcher_round.png", format="PNG", optimize=True
        )
        resize_hq(fg_master, (adaptive_px, adaptive_px)).save(
            d / "ic_launcher_foreground.png", format="PNG", optimize=True
        )
        resize_hq(bg_master, (adaptive_px, adaptive_px)).save(
            d / "ic_launcher_background.png", format="PNG", optimize=True
        )


def generate_macos(src: Image.Image, out_dir: Path, bg_color: tuple[int, int, int]) -> None:
    macos_dir = out_dir / "macos"
    iconset_dir = macos_dir / "AppIcon.iconset"
    iconset_dir.mkdir(parents=True, exist_ok=True)

    master = make_macos_master(src, bg_color)
    save_icns(master, macos_dir / "AppIcon.icns")

    iconset_specs = [
        ("icon_16x16.png", 16),
        ("icon_16x16@2x.png", 32),
        ("icon_32x32.png", 32),
        ("icon_32x32@2x.png", 64),
        ("icon_128x128.png", 128),
        ("icon_128x128@2x.png", 256),
        ("icon_256x256.png", 256),
        ("icon_256x256@2x.png", 512),
        ("icon_512x512.png", 512),
        ("icon_512x512@2x.png", 1024),
    ]
    for name, px in iconset_specs:
        im = master if px == 1024 else resize_hq(master, (px, px))
        im.save(iconset_dir / name, format="PNG", optimize=True)


def generate_windows(src: Image.Image, out_dir: Path) -> None:
    win_dir = out_dir / "windows"
    win_dir.mkdir(parents=True, exist_ok=True)

    # Multi-resolution transparent ICO
    save_ico(src, win_dir / "app.ico", [16, 24, 32, 48, 64, 128, 256])

    # MSIX / UWP / Microsoft Store PNGs (transparent allowed)
    tile_specs = [
        ("Square44x44Logo.png", (44, 44), 1.0),
        ("StoreLogo.png", (50, 50), 1.0),
        ("Square150x150Logo.png", (150, 150), 0.88),
        ("Square310x310Logo.png", (310, 310), 0.88),
        ("Wide310x150Logo.png", (310, 150), 0.80),
        ("StoreListing300x300.png", (300, 300), 0.90),
    ]
    for name, dims, scale in tile_specs:
        im = place_on_canvas(src, dims, scale=scale, bg_color=None)
        im.save(win_dir / name, format="PNG", optimize=True)


def generate_linux(src: Image.Image, out_dir: Path) -> None:
    hicolor = out_dir / "linux" / "hicolor"
    for px in [16, 24, 32, 48, 64, 128, 256, 512]:
        d = hicolor / f"{px}x{px}" / "apps"
        d.mkdir(parents=True, exist_ok=True)
        resize_hq(src, (px, px)).save(d / "mochi.png", format="PNG", optimize=True)


def generate_web(src: Image.Image, out_dir: Path, bg_color: tuple[int, int, int], bg_hex: str) -> None:
    web_dir = out_dir / "web"
    web_dir.mkdir(parents=True, exist_ok=True)

    # Favicon ICO & PNGs (transparent)
    save_ico(src, web_dir / "favicon.ico", [16, 32, 48])
    for px in [16, 32, 48]:
        resize_hq(src, (px, px)).save(web_dir / f"favicon-{px}x{px}.png", format="PNG", optimize=True)

    # Apple Touch Icon (180x180, strict RGB — iOS Safari turns alpha black)
    place_on_canvas(src, (180, 180), scale=0.92, bg_color=bg_color).save(
        web_dir / "apple-touch-icon.png", format="PNG", optimize=True
    )

    # Standard PWA Android Chrome icons (transparent)
    for px in [192, 512]:
        resize_hq(src, (px, px)).save(
            web_dir / f"android-chrome-{px}x{px}.png", format="PNG", optimize=True
        )

    # Maskable PWA icons (strict RGB, logo fits comfortably inside 80% safe zone)
    for px in [192, 512]:
        place_on_canvas(src, (px, px), scale=0.82, bg_color=bg_color).save(
            web_dir / f"maskable-icon-{px}x{px}.png", format="PNG", optimize=True
        )

    # Windows pinned tile
    place_on_canvas(src, (150, 150), scale=0.85, bg_color=None).save(
        web_dir / "mstile-150x150.png", format="PNG", optimize=True
    )

    # OpenGraph / Social share preview (1200x630, strict RGB)
    place_on_canvas(src, (1200, 630), scale=0.78, bg_color=bg_color).save(
        web_dir / "og-image-1200x630.png", format="PNG", optimize=True
    )

    # Ready-to-use site.webmanifest
    manifest = {
        "name": "Mochi",
        "short_name": "Mochi",
        "icons": [
            {
                "src": "/android-chrome-192x192.png",
                "sizes": "192x192",
                "type": "image/png",
                "purpose": "any",
            },
            {
                "src": "/android-chrome-512x512.png",
                "sizes": "512x512",
                "type": "image/png",
                "purpose": "any",
            },
            {
                "src": "/maskable-icon-192x192.png",
                "sizes": "192x192",
                "type": "image/png",
                "purpose": "maskable",
            },
            {
                "src": "/maskable-icon-512x512.png",
                "sizes": "512x512",
                "type": "image/png",
                "purpose": "maskable",
            },
        ],
        "theme_color": bg_hex,
        "background_color": bg_hex,
        "display": "standalone",
    }
    (web_dir / "site.webmanifest").write_text(
        json.dumps(manifest, indent=2) + "\n", encoding="utf-8"
    )


def main() -> None:
    parser = argparse.ArgumentParser(description="Generate multi-platform icons from logo.png")
    parser.add_argument(
        "--input",
        type=Path,
        default=Path(__file__).parent / "logo.png",
        help="Path to source RGBA PNG (default: ./logo.png)",
    )
    parser.add_argument(
        "--output",
        type=Path,
        default=Path(__file__).parent / "output",
        help="Output directory (default: ./output)",
    )
    parser.add_argument(
        "--bg",
        type=str,
        default=DEFAULT_BG,
        help=f"Opaque background hex color for non-transparent platforms (default: {DEFAULT_BG})",
    )
    args = parser.parse_args()

    bg_color = parse_hex_color(args.bg)
    bg_hex = f"#{bg_color[0]:02X}{bg_color[1]:02X}{bg_color[2]:02X}"

    src = Image.open(args.input).convert("RGBA")
    print(f"Loaded {args.input} ({src.size[0]}x{src.size[1]}, {src.mode})")
    print(f"Opaque background color: {bg_hex}")

    generate_ios(src, args.output, bg_color)
    generate_android(src, args.output, bg_color)
    generate_macos(src, args.output, bg_color)
    generate_windows(src, args.output)
    generate_linux(src, args.output)
    generate_web(src, args.output, bg_color, bg_hex)

    total_files = sum(1 for p in args.output.rglob("*") if p.is_file())
    print(f"Done! Generated {total_files} files in {args.output}")


if __name__ == "__main__":
    main()
