/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use mochi_script::api::{
	mochi_find_entity_by_name, mochi_play_sound, mochi_set_point_light_color, mochi_set_visible, take_requested_sounds,
};


#[test]
fn script_play_sound_queues_and_clamps_volume() {
	// Drain any prior requests
	let _ = take_requested_sounds();

	let path = "audio/step.wav";
	mochi_play_sound(path.as_ptr(), path.len(), 6.0);
	mochi_play_sound(path.as_ptr(), path.len(), -0.5);
	// Null / empty paths must be safely ignored
	mochi_play_sound(std::ptr::null(), 0, 1.0);

	let requests = take_requested_sounds();
	assert_eq!(requests.len(), 2);
	assert_eq!(requests[0].path, "audio/step.wav");
	assert!((requests[0].volume - 4.0).abs() < 1e-6);
	assert!((requests[1].volume - 0.0).abs() < 1e-6);

	// Subsequent drain must be empty
	assert!(take_requested_sounds().is_empty());
}

#[test]
fn script_scene_abi_is_safe_without_active_scene_context() {
	// Without an active scene context, lookups return 0 and mutators are safe no-ops.
	let name = "Player";
	assert_eq!(mochi_find_entity_by_name(name.as_ptr(), name.len()), 0);
	assert_eq!(mochi_find_entity_by_name(std::ptr::null(), 0), 0);
	mochi_set_visible(42, false);
	mochi_set_point_light_color(42, 1.0, 0.5, 0.25);
}
