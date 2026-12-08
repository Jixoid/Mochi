// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use mochi_files::mscene_raw::RawScene;
use serde::{Deserialize, Serialize};

use super::state::OrbitCameraState;


#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewportShadingMode {
	#[default]
	Lit,
	Unlit,
	Wireframe,
	Normals,
	RoughnessMetallic,
	Velocity,
	ShadowCascades,
	ClusterDensity,
}

impl ViewportShadingMode {
	pub const ALL: [Self; 8] = [
		Self::Lit,
		Self::Unlit,
		Self::Wireframe,
		Self::Normals,
		Self::RoughnessMetallic,
		Self::Velocity,
		Self::ShadowCascades,
		Self::ClusterDensity,
	];

	pub fn label(self) -> &'static str {
		match self {
			Self::Lit => "Lit (PBR)",
			Self::Unlit => "Unlit",
			Self::Wireframe => "Wireframe",
			Self::Normals => "Normals",
			Self::RoughnessMetallic => "Roughness / Metallic",
			Self::Velocity => "Velocity Buffer",
			Self::ShadowCascades => "Shadow Cascades",
			Self::ClusterDensity => "Light Cluster Density",
		}
	}
}


#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CameraViewPreset {
	Perspective,
	Top,
	Front,
	Right,
}

impl CameraViewPreset {
	pub fn apply(self, cam: &mut OrbitCameraState) {
		match self {
			Self::Perspective => {
				cam.yaw_deg = 25.0;
				cam.pitch_deg = 20.0;
			}
			Self::Top => {
				cam.yaw_deg = 0.0;
				cam.pitch_deg = 89.0;
			}
			Self::Front => {
				cam.yaw_deg = 0.0;
				cam.pitch_deg = 0.0;
			}
			Self::Right => {
				cam.yaw_deg = 90.0;
				cam.pitch_deg = 0.0;
			}
		}
	}
}


pub fn pick_entities_in_rect(
	scene: &RawScene,
	cam: &OrbitCameraState,
	rect_min: [f32; 2],
	rect_max: [f32; 2],
	vp_w: f32,
	vp_h: f32,
) -> Vec<usize> {
	if vp_w <= 1.0 || vp_h <= 1.0 {
		return Vec::new();
	}
	let min_x = rect_min[0].min(rect_max[0]);
	let max_x = rect_min[0].max(rect_max[0]);
	let min_y = rect_min[1].min(rect_max[1]);
	let max_y = rect_min[1].max(rect_max[1]);

	let eye_arr = cam.eye_position();
	let eye = mochi::math::Vec3::new(eye_arr[0], eye_arr[1], eye_arr[2]);
	let target = mochi::math::Vec3::new(cam.target[0], cam.target[1], cam.target[2]);
	let fwd = (target - eye).normalize();
	let right = fwd.cross(&mochi::math::Vec3::new(0.0, 1.0, 0.0)).normalize();
	let up = right.cross(&fwd).normalize();
	let aspect = vp_w / vp_h;
	let tan_half_fov = (55.0f32.to_radians() * 0.5).tan();

	let mut selected = Vec::new();
	for (idx, entity) in scene.entities.iter().enumerate() {
		let pos = mochi::math::Vec3::new(
			entity.transform.translation[0],
			entity.transform.translation[1],
			entity.transform.translation[2],
		);
		let rel = pos - eye;
		let z = rel.dot(&fwd);
		if z <= 0.05 {
			continue;
		}
		let x_cam = rel.dot(&right);
		let y_cam = rel.dot(&up);
		let ndc_x = x_cam / (z * tan_half_fov * aspect);
		let ndc_y = y_cam / (z * tan_half_fov);
		let sx = (ndc_x * 0.5 + 0.5) * vp_w;
		let sy = (0.5 - ndc_y * 0.5) * vp_h;
		if sx >= min_x && sx <= max_x && sy >= min_y && sy <= max_y {
			selected.push(idx);
		}
	}
	selected
}


#[cfg(test)]
mod tests {
	use super::*;
	use mochi_files::mscene_raw::{RawEntity, RawTransform};

	#[test]
	fn marquee_selection_picks_entities_inside_screen_box() {
		let mut cam = OrbitCameraState {
			target: [0.0, 0.0, 0.0],
			yaw_deg: 0.0,
			pitch_deg: 0.0,
			distance: 10.0,
			..Default::default()
		};

		let scene = RawScene {
			name: "Marquee".into(),
			entities: vec![
				RawEntity {
					name: "Center".into(),
					transform: RawTransform {
						translation: [0.0, 0.0, 0.0],
						..Default::default()
					},
					..Default::default()
				},
				RawEntity {
					name: "FarRight".into(),
					transform: RawTransform {
						translation: [30.0, 0.0, 0.0],
						..Default::default()
					},
					..Default::default()
				},
			],
			..Default::default()
		};

		let hits = pick_entities_in_rect(&scene, &cam, [300.0, 200.0], [500.0, 400.0], 800.0, 600.0);
		assert_eq!(hits, vec![0]);

		CameraViewPreset::Top.apply(&mut cam);
		assert!((cam.pitch_deg - 89.0).abs() < 1e-4);
	}
}
