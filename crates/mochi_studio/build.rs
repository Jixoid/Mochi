// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use image::imageops::{self, FilterType};
use image::{ImageFormat, Rgba, RgbaImage};


const BG_RGB: [u8; 3] = [0xFF, 0xF8, 0xF4];

fn main() {
	let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR not set"));
	let logo_path = manifest_dir.join("../../icon/logo.png");

	println!("cargo:rerun-if-changed={}", logo_path.display());
	println!("cargo:rerun-if-env-changed=MOCHI_ANDROID_RES_OUT");

	let src = image::open(&logo_path)
		.unwrap_or_else(|e| panic!("failed to open {}: {e}", logo_path.display()))
		.to_rgba8();

	let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));

	// Studio window icon
	let icon_256 = imageops::resize(&src, 256, 256, FilterType::Lanczos3);
	save_png(&icon_256, &out_dir.join("mochi_icon_256.png"));

	// Android launcher mipmaps
	let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
	let android_res_env = env::var_os("MOCHI_ANDROID_RES_OUT").map(PathBuf::from);
	if target_os == "android" || android_res_env.is_some() {
		let res_dir = android_res_env.unwrap_or_else(|| out_dir.join("android_res"));
		generate_android_mipmaps(&src, &res_dir);
	}
}

fn save_png(img: &RgbaImage, path: &Path) {
	if let Some(parent) = path.parent() {
		fs::create_dir_all(parent)
			.unwrap_or_else(|e| panic!("failed to create directory {}: {e}", parent.display()));
	}
	img.save_with_format(path, ImageFormat::Png)
		.unwrap_or_else(|e| panic!("failed to save {}: {e}", path.display()));
}

fn place_on_canvas(src: &RgbaImage, size: u32, scale: f32, bg: Option<[u8; 3]>) -> RgbaImage {
	let target = ((size as f32) * scale).round().max(1.0) as u32;
	let resized = imageops::resize(src, target, target, FilterType::Lanczos3);
	let offset = i64::from((size - target) / 2);

	let fill = match bg {
		Some([r, g, b]) => Rgba([r, g, b, 255]),
		None => Rgba([0, 0, 0, 0]),
	};
	let mut canvas = RgbaImage::from_pixel(size, size, fill);
	imageops::overlay(&mut canvas, &resized, offset, offset);
	canvas
}

fn apply_rounded_rect_mask(img: &mut RgbaImage, radius: f32) {
	let (w, h) = img.dimensions();
	let wf = w as f32;
	let hf = h as f32;
	for y in 0..h {
		for x in 0..w {
			let px = x as f32 + 0.5;
			let py = y as f32 + 0.5;
			let dx = (radius - px).max(0.0).max(px - (wf - radius));
			let dy = (radius - py).max(0.0).max(py - (hf - radius));
			let dist = (dx * dx + dy * dy).sqrt() - radius;
			let coverage = (0.5 - dist).clamp(0.0, 1.0);
			let pixel = img.get_pixel_mut(x, y);
			pixel.0[3] = ((pixel.0[3] as f32) * coverage).round() as u8;
		}
	}
}

fn apply_circle_mask(img: &mut RgbaImage) {
	let (w, h) = img.dimensions();
	let cx = w as f32 * 0.5;
	let cy = h as f32 * 0.5;
	let radius = cx.min(cy);
	for y in 0..h {
		for x in 0..w {
			let dx = (x as f32 + 0.5) - cx;
			let dy = (y as f32 + 0.5) - cy;
			let dist = (dx * dx + dy * dy).sqrt() - radius;
			let coverage = (0.5 - dist).clamp(0.0, 1.0);
			let pixel = img.get_pixel_mut(x, y);
			pixel.0[3] = ((pixel.0[3] as f32) * coverage).round() as u8;
		}
	}
}

fn generate_android_mipmaps(src: &RgbaImage, res_dir: &Path) {
	let mut legacy_master = place_on_canvas(src, 512, 0.90, Some(BG_RGB));
	apply_rounded_rect_mask(&mut legacy_master, 102.0);

	let mut round_master = place_on_canvas(src, 512, 0.82, Some(BG_RGB));
	apply_circle_mask(&mut round_master);

	let fg_master = place_on_canvas(src, 432, 0.70, None);
	let bg_pixel = Rgba([BG_RGB[0], BG_RGB[1], BG_RGB[2], 255]);

	const DENSITIES: [(&str, u32, u32); 5] = [
		("mipmap-mdpi", 48, 108),
		("mipmap-hdpi", 72, 162),
		("mipmap-xhdpi", 96, 216),
		("mipmap-xxhdpi", 144, 324),
		("mipmap-xxxhdpi", 192, 432),
	];

	for (folder, legacy_px, adaptive_px) in DENSITIES {
		let dir = res_dir.join(folder);
		save_png(
			&imageops::resize(&legacy_master, legacy_px, legacy_px, FilterType::Lanczos3),
			&dir.join("ic_launcher.png"),
		);
		save_png(
			&imageops::resize(&round_master, legacy_px, legacy_px, FilterType::Lanczos3),
			&dir.join("ic_launcher_round.png"),
		);
		save_png(
			&imageops::resize(&fg_master, adaptive_px, adaptive_px, FilterType::Lanczos3),
			&dir.join("ic_launcher_foreground.png"),
		);
		save_png(
			&RgbaImage::from_pixel(adaptive_px, adaptive_px, bg_pixel),
			&dir.join("ic_launcher_background.png"),
		);
	}
}
