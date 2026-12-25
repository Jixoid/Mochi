// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_ecs::Component;
use mochi_math::Vec3;
use mochi_phi::{ColliderShape, CollisionFilter, ONE_WAY_LAYER, PhysicsMaterial};
use mochi_reflect::Reflect;


#[derive(Reflect, Copy, Clone, Debug, PartialEq)]
pub struct ColliderMaterial {
	#[reflect(range(0.0, 1.0))]
	pub friction: f32,
	/// Bounciness: 0 absorbs the impact, 1 bounces back fully.
	#[reflect(range(0.0, 1.0))]
	pub restitution: f32,
	/// kg/m³; backends that derive mass from shapes use it.
	pub density: f32,
}

impl Default for ColliderMaterial {
	fn default() -> Self {
		let m = PhysicsMaterial::default();
		Self {
			friction: m.friction,
			restitution: m.restitution,
			density: m.density,
		}
	}
}

impl From<ColliderMaterial> for PhysicsMaterial {
	fn from(m: ColliderMaterial) -> Self {
		Self { friction: m.friction, restitution: m.restitution, density: m.density }
	}
}

/// Collision filtering: two colliders touch when each one's `layer` bits overlap the other's `mask`.
#[derive(Reflect, Copy, Clone, Debug, PartialEq, Eq)]
pub struct CollisionLayers {
	pub layer: u32,
	pub mask: u32,
}

impl Default for CollisionLayers {
	fn default() -> Self {
		let f = CollisionFilter::default();
		Self {
			layer: f.layer,
			mask: f.mask,
		}
	}
}

impl CollisionLayers {
	pub(crate) fn filter(self, one_way: bool) -> CollisionFilter {
		CollisionFilter::new(if one_way { ONE_WAY_LAYER } else { self.layer }, self.mask)
	}
}


/// What every collider shares; the shape is the only difference between the collider components.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct ColliderParams {
	pub(crate) center: Vec3<f32>,
	pub(crate) is_trigger: bool,
	pub(crate) one_way: bool,
	pub(crate) material: ColliderMaterial,
	pub(crate) layers: CollisionLayers,
}

pub(crate) trait Collider: Component + Copy {
	fn shape(&self) -> ColliderShape;
	fn params(&self) -> ColliderParams;
}

macro_rules! collider {
	($(#[$doc:meta])* $name:ident { $($(#[$fattr:meta])* $field:ident: $ty:ty = $default:expr),* $(,)? } => |$s:ident| $shape:expr) => {
		$(#[$doc])*
		#[derive(Component, Copy, Clone, Debug, PartialEq)]
		#[component(category = "Physics")]
		pub struct $name {
			$($(#[$fattr])* pub $field: $ty,)*
			/// Offset from the entity's origin, in the entity's local space.
			pub center: Vec3<f32>,
			/// Reports overlaps to scripts instead of colliding.
			pub is_trigger: bool,
			/// A platform that characters jump through from below and stand on. It is on layer 31 instead of its own
			/// layers, and other bodies collide with it from every side.
			pub one_way: bool,
			pub material: ColliderMaterial,
			pub layers: CollisionLayers,
		}

		impl Default for $name {
			fn default() -> Self {
				Self {
					$($field: $default,)*
					center: Vec3::ZERO,
					is_trigger: false,
					one_way: false,
					material: ColliderMaterial::default(),
					layers: CollisionLayers::default(),
				}
			}
		}

		impl Collider for $name {
			fn shape(&self) -> ColliderShape {
				let $s = self;
				$shape
			}

			fn params(&self) -> ColliderParams {
				ColliderParams {
					center: self.center,
					is_trigger: self.is_trigger,
					one_way: self.one_way,
					material: self.material,
					layers: self.layers,
				}
			}
		}
	};
}

collider!(
	/// Box collider.
	BoxCollider {
		half_extents: Vec3<f32> = Vec3::new(0.5, 0.5, 0.5),
	} => |c| ColliderShape::Box { half_extents: c.half_extents }
);

collider!(
	/// Sphere collider.
	SphereCollider {
		#[reflect(range(0.0, 1000.0))]
		radius: f32 = 0.5,
	} => |c| ColliderShape::Sphere { radius: c.radius }
);

collider!(
	/// Capsule along the entity's Y axis; `height` is the length of the straight part between the caps.
	CapsuleCollider {
		#[reflect(range(0.0, 1000.0))]
		radius: f32 = 0.5,
		#[reflect(range(0.0, 1000.0))]
		height: f32 = 1.0,
	} => |c| ColliderShape::Capsule { radius: c.radius, height: c.height }
);

collider!(
	/// Cylinder along the entity's Y axis.
	CylinderCollider {
		#[reflect(range(0.0, 1000.0))]
		radius: f32 = 0.5,
		#[reflect(range(0.0, 1000.0))]
		height: f32 = 1.0,
	} => |c| ColliderShape::Cylinder { radius: c.radius, height: c.height }
);


/// Makes the solid tiles of the entity's tilemap collide. Their shapes come from its sprite sheet.
#[derive(Component, Copy, Clone, Debug, PartialEq)]
#[component(category = "Physics")]
pub struct TilemapCollider {
	/// How far it reaches along the entity's Z axis, half of it to each side.
	#[reflect(range(0.0, 1000.0))]
	pub depth: f32,
	/// Reports overlaps to scripts instead of colliding.
	pub is_trigger: bool,
	pub material: ColliderMaterial,
	pub layers: CollisionLayers,
}

impl Default for TilemapCollider {
	fn default() -> Self {
		Self {
			depth: 2.0,
			is_trigger: false,
			material: ColliderMaterial::default(),
			layers: CollisionLayers::default(),
		}
	}
}

/// The shapes of a [`TilemapCollider`] with their centers, added by the engine.
#[derive(Clone, Debug, PartialEq)]
pub struct TilemapColliderShapes {
	/// Differs whenever `shapes` does.
	pub version: u64,
	pub shapes: Vec<(Vec3<f32>, ColliderShape)>,
	/// Platforms that characters jump through from below.
	pub one_way: Vec<(Vec3<f32>, ColliderShape)>,
}
