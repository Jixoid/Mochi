// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::f32::consts::PI;


/// Easing curves (Penner). `apply` maps normalized time in `[0, 1]` to progress;
/// `Back` and `Elastic` overshoot outside `[0, 1]` by design.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Ease {
	#[default]
	Linear,
	InSine,
	OutSine,
	InOutSine,
	InQuad,
	OutQuad,
	InOutQuad,
	InCubic,
	OutCubic,
	InOutCubic,
	InQuart,
	OutQuart,
	InOutQuart,
	InQuint,
	OutQuint,
	InOutQuint,
	InExpo,
	OutExpo,
	InOutExpo,
	InCirc,
	OutCirc,
	InOutCirc,
	InBack,
	OutBack,
	InOutBack,
	InElastic,
	OutElastic,
	InOutElastic,
	InBounce,
	OutBounce,
	InOutBounce,
}

impl Ease {
	pub const ALL: [Self; 31] = [
		Self::Linear,
		Self::InSine,
		Self::OutSine,
		Self::InOutSine,
		Self::InQuad,
		Self::OutQuad,
		Self::InOutQuad,
		Self::InCubic,
		Self::OutCubic,
		Self::InOutCubic,
		Self::InQuart,
		Self::OutQuart,
		Self::InOutQuart,
		Self::InQuint,
		Self::OutQuint,
		Self::InOutQuint,
		Self::InExpo,
		Self::OutExpo,
		Self::InOutExpo,
		Self::InCirc,
		Self::OutCirc,
		Self::InOutCirc,
		Self::InBack,
		Self::OutBack,
		Self::InOutBack,
		Self::InElastic,
		Self::OutElastic,
		Self::InOutElastic,
		Self::InBounce,
		Self::OutBounce,
		Self::InOutBounce,
	];

	pub fn name(self) -> &'static str {
		match self {
			Self::Linear => "Linear",
			Self::InSine => "InSine",
			Self::OutSine => "OutSine",
			Self::InOutSine => "InOutSine",
			Self::InQuad => "InQuad",
			Self::OutQuad => "OutQuad",
			Self::InOutQuad => "InOutQuad",
			Self::InCubic => "InCubic",
			Self::OutCubic => "OutCubic",
			Self::InOutCubic => "InOutCubic",
			Self::InQuart => "InQuart",
			Self::OutQuart => "OutQuart",
			Self::InOutQuart => "InOutQuart",
			Self::InQuint => "InQuint",
			Self::OutQuint => "OutQuint",
			Self::InOutQuint => "InOutQuint",
			Self::InExpo => "InExpo",
			Self::OutExpo => "OutExpo",
			Self::InOutExpo => "InOutExpo",
			Self::InCirc => "InCirc",
			Self::OutCirc => "OutCirc",
			Self::InOutCirc => "InOutCirc",
			Self::InBack => "InBack",
			Self::OutBack => "OutBack",
			Self::InOutBack => "InOutBack",
			Self::InElastic => "InElastic",
			Self::OutElastic => "OutElastic",
			Self::InOutElastic => "InOutElastic",
			Self::InBounce => "InBounce",
			Self::OutBounce => "OutBounce",
			Self::InOutBounce => "InOutBounce",
		}
	}

	/// Case-insensitive lookup by [`Ease::name`].
	pub fn from_name(name: &str) -> Option<Self> {
		Self::ALL.into_iter().find(|e| e.name().eq_ignore_ascii_case(name))
	}

	pub fn apply(self, t: f32) -> f32 {
		let t = t.clamp(0.0, 1.0);
		match self {
			Self::Linear => t,
			Self::InSine => 1.0 - (t * PI * 0.5).cos(),
			Self::OutSine => (t * PI * 0.5).sin(),
			Self::InOutSine => -((PI * t).cos() - 1.0) * 0.5,
			Self::InQuad => power_in(t, 2),
			Self::OutQuad => power_out(t, 2),
			Self::InOutQuad => power_in_out(t, 2),
			Self::InCubic => power_in(t, 3),
			Self::OutCubic => power_out(t, 3),
			Self::InOutCubic => power_in_out(t, 3),
			Self::InQuart => power_in(t, 4),
			Self::OutQuart => power_out(t, 4),
			Self::InOutQuart => power_in_out(t, 4),
			Self::InQuint => power_in(t, 5),
			Self::OutQuint => power_out(t, 5),
			Self::InOutQuint => power_in_out(t, 5),
			Self::InExpo => {
				if t == 0.0 { 0.0 } else { 2f32.powf(10.0 * t - 10.0) }
			}
			Self::OutExpo => {
				if t == 1.0 { 1.0 } else { 1.0 - 2f32.powf(-10.0 * t) }
			}
			Self::InOutExpo => {
				if t == 0.0 || t == 1.0 {
					t
				} else if t < 0.5 {
					2f32.powf(20.0 * t - 10.0) * 0.5
				} else {
					(2.0 - 2f32.powf(-20.0 * t + 10.0)) * 0.5
				}
			}
			Self::InCirc => 1.0 - (1.0 - t * t).max(0.0).sqrt(),
			Self::OutCirc => (1.0 - (t - 1.0) * (t - 1.0)).max(0.0).sqrt(),
			Self::InOutCirc => {
				if t < 0.5 {
					(1.0 - (1.0 - (2.0 * t).powi(2)).max(0.0).sqrt()) * 0.5
				} else {
					((1.0 - (-2.0 * t + 2.0).powi(2)).max(0.0).sqrt() + 1.0) * 0.5
				}
			}
			Self::InBack => BACK_C3 * t * t * t - BACK_C1 * t * t,
			Self::OutBack => 1.0 + BACK_C3 * (t - 1.0).powi(3) + BACK_C1 * (t - 1.0).powi(2),
			Self::InOutBack => {
				let c2 = BACK_C1 * 1.525;
				if t < 0.5 {
					((2.0 * t).powi(2) * ((c2 + 1.0) * 2.0 * t - c2)) * 0.5
				} else {
					((2.0 * t - 2.0).powi(2) * ((c2 + 1.0) * (t * 2.0 - 2.0) + c2) + 2.0) * 0.5
				}
			}
			Self::InElastic => {
				if t == 0.0 || t == 1.0 {
					t
				} else {
					-(2f32.powf(10.0 * t - 10.0)) * ((10.0 * t - 10.75) * ELASTIC_C4).sin()
				}
			}
			Self::OutElastic => {
				if t == 0.0 || t == 1.0 {
					t
				} else {
					2f32.powf(-10.0 * t) * ((10.0 * t - 0.75) * ELASTIC_C4).sin() + 1.0
				}
			}
			Self::InOutElastic => {
				if t == 0.0 || t == 1.0 {
					t
				} else if t < 0.5 {
					-(2f32.powf(20.0 * t - 10.0) * ((20.0 * t - 11.125) * ELASTIC_C5).sin()) * 0.5
				} else {
					2f32.powf(-20.0 * t + 10.0) * ((20.0 * t - 11.125) * ELASTIC_C5).sin() * 0.5 + 1.0
				}
			}
			Self::InBounce => 1.0 - bounce_out(1.0 - t),
			Self::OutBounce => bounce_out(t),
			Self::InOutBounce => {
				if t < 0.5 {
					(1.0 - bounce_out(1.0 - 2.0 * t)) * 0.5
				} else {
					(1.0 + bounce_out(2.0 * t - 1.0)) * 0.5
				}
			}
		}
	}
}

const BACK_C1: f32 = 1.70158;
const BACK_C3: f32 = BACK_C1 + 1.0;
const ELASTIC_C4: f32 = 2.0 * PI / 3.0;
const ELASTIC_C5: f32 = 2.0 * PI / 4.5;

fn power_in(t: f32, n: i32) -> f32 {
	t.powi(n)
}

fn power_out(t: f32, n: i32) -> f32 {
	1.0 - (1.0 - t).powi(n)
}

fn power_in_out(t: f32, n: i32) -> f32 {
	if t < 0.5 {
		2f32.powi(n - 1) * t.powi(n)
	} else {
		1.0 - (-2.0 * t + 2.0).powi(n) * 0.5
	}
}

fn bounce_out(t: f32) -> f32 {
	const N1: f32 = 7.5625;
	const D1: f32 = 2.75;
	if t < 1.0 / D1 {
		N1 * t * t
	} else if t < 2.0 / D1 {
		let t = t - 1.5 / D1;
		N1 * t * t + 0.75
	} else if t < 2.5 / D1 {
		let t = t - 2.25 / D1;
		N1 * t * t + 0.9375
	} else {
		let t = t - 2.625 / D1;
		N1 * t * t + 0.984375
	}
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_curve_starts_at_zero_and_ends_at_one() {
		for e in Ease::ALL {
			assert!(e.apply(0.0).abs() < 1e-5, "{e:?}(0) = {}", e.apply(0.0));
			assert!((e.apply(1.0) - 1.0).abs() < 1e-5, "{e:?}(1) = {}", e.apply(1.0));
			assert!(e.apply(-1.0).abs() < 1e-5 && (e.apply(2.0) - 1.0).abs() < 1e-5, "{e:?} must clamp input");
		}
	}

	#[test]
	fn in_out_curves_are_symmetric_and_pass_through_half() {
		for e in Ease::ALL.into_iter().filter(|e| e.name().starts_with("InOut")) {
			assert!((e.apply(0.5) - 0.5).abs() < 1e-4, "{e:?}(0.5) = {}", e.apply(0.5));
			for i in 1..10 {
				let t = i as f32 / 20.0;
				assert!((e.apply(t) + e.apply(1.0 - t) - 1.0).abs() < 1e-4, "{e:?} not point-symmetric at {t}");
			}
		}
	}

	#[test]
	fn monotonic_families_never_decrease_and_overshooting_ones_do_overshoot() {
		let overshoots = |e: Ease| e.name().contains("Back") || e.name().contains("Elastic") || e.name().contains("Bounce");
		for e in Ease::ALL.into_iter().filter(|e| !overshoots(*e)) {
			let mut prev = 0.0;
			for i in 0..=100 {
				let v = e.apply(i as f32 / 100.0);
				assert!(v >= prev - 1e-6, "{e:?} decreases at {i}");
				prev = v;
			}
		}
		assert!(Ease::InBack.apply(0.2) < 0.0);
		assert!(Ease::OutBack.apply(0.8) > 1.0);
		assert!(Ease::OutElastic.apply(0.1) > 1.0);
		assert!((Ease::OutCubic.apply(0.5) - 0.875).abs() < 1e-6);
	}

	#[test]
	fn names_round_trip() {
		for e in Ease::ALL {
			assert_eq!(Ease::from_name(e.name()), Some(e));
			assert_eq!(Ease::from_name(&e.name().to_lowercase()), Some(e));
		}
		assert_eq!(Ease::from_name("Wobble"), None);
	}
}
