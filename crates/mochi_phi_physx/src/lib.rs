// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::{Mutex, OnceLock};

use mochi_math::{Quat as MQuat, Vec3 as MVec3};
use mochi_phi::{
	BodyDef, BodyHandle, BodyType, ColliderDef, ColliderHandle, ColliderShape, ContactManifold, DistanceJointDef, FixedJointDef, JointHandle,
	LockAxis, PhiBackend, PhiError, PhiResult, PhiWorld, PhysicsConfig, PhysicsEvent, Ray, RaycastHit, RevoluteJointDef, SpringJointDef,
	SweepHit,
};
use physx_sys::*;


// Process-wide PhysX Foundation & Physics singleton (PhysX allows only one
// PxFoundation per process).

struct PhysXRuntime {
	_foundation: *mut PxFoundation,
	physics: *mut PxPhysics,
}

unsafe impl Send for PhysXRuntime {}
unsafe impl Sync for PhysXRuntime {}

static PHYSX_RUNTIME: OnceLock<Result<PhysXRuntime, String>> = OnceLock::new();

fn physx_runtime() -> PhiResult<&'static PhysXRuntime> {
	let res = PHYSX_RUNTIME.get_or_init(|| unsafe {
		let foundation = physx_create_foundation();
		if foundation.is_null() {
			return Err("physx_create_foundation returned null".into());
		}
		let physics = physx_create_physics(foundation);
		if physics.is_null() {
			PxFoundation_release_mut(foundation);
			return Err("physx_create_physics returned null".into());
		}
		phys_PxInitExtensions(physics, null_mut());
		Ok(PhysXRuntime {
			_foundation: foundation,
			physics,
		})
	});
	res.as_ref().map_err(|e| PhiError::SimulationError(e.clone()))
}

// Math & conversion helpers

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
struct PxSimdGuard {
	prev: u32,
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[allow(deprecated)]
impl PxSimdGuard {
	#[inline]
	fn enter() -> Self {
		#[cfg(target_arch = "x86")]
		use std::arch::x86::{_mm_getcsr, _mm_setcsr, _MM_FLUSH_ZERO_ON, _MM_MASK_MASK};
		#[cfg(target_arch = "x86_64")]
		use std::arch::x86_64::{_mm_getcsr, _mm_setcsr, _MM_FLUSH_ZERO_ON, _MM_MASK_MASK};
		unsafe {
			let prev = _mm_getcsr();
			_mm_setcsr(_MM_MASK_MASK | _MM_FLUSH_ZERO_ON | (1 << 6));
			Self { prev }
		}
	}
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[allow(deprecated)]
impl Drop for PxSimdGuard {
	#[inline]
	fn drop(&mut self) {
		#[cfg(target_arch = "x86")]
		use std::arch::x86::{_mm_setcsr, _MM_EXCEPT_MASK};
		#[cfg(target_arch = "x86_64")]
		use std::arch::x86_64::{_mm_setcsr, _MM_EXCEPT_MASK};
		unsafe {
			_mm_setcsr(self.prev & !_MM_EXCEPT_MASK);
		}
	}
}

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
struct PxSimdGuard;

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
impl PxSimdGuard {
	#[inline]
	fn enter() -> Self {
		Self
	}
}

#[inline]
fn to_px_vec3(v: MVec3<f32>) -> PxVec3 {
	PxVec3 { x: v.x, y: v.y, z: v.z }
}

#[inline]
fn from_px_vec3(v: PxVec3) -> MVec3<f32> {
	MVec3::new(v.x, v.y, v.z)
}

#[inline]
fn to_px_quat(q: MQuat<f32>) -> PxQuat {
	let n = q.normalize();
	PxQuat {
		x: n.x,
		y: n.y,
		z: n.z,
		w: n.w,
	}
}

#[inline]
fn from_px_quat(q: PxQuat) -> MQuat<f32> {
	MQuat::new(q.x, q.y, q.z, q.w)
}

#[inline]
fn to_px_transform(pos: MVec3<f32>, rot: MQuat<f32>) -> PxTransform {
	PxTransform {
		q: to_px_quat(rot),
		p: to_px_vec3(pos),
	}
}

/// PhysX capsules are aligned along the local X axis; Mochi capsules are aligned along Y.
#[inline]
fn capsule_y_to_x_quat() -> MQuat<f32> {
	// +90 deg around Z rotates X -> Y
	let s = std::f32::consts::FRAC_1_SQRT_2;
	MQuat::new(0.0, 0.0, s, s)
}

fn lock_axes_to_px(axes: LockAxis) -> PxRigidDynamicLockFlags {
	let mut bits: u8 = 0;
	if axes.contains(LockAxis::TranslationX) {
		bits |= PxRigidDynamicLockFlag::LockLinearX as u8;
	}
	if axes.contains(LockAxis::TranslationY) {
		bits |= PxRigidDynamicLockFlag::LockLinearY as u8;
	}
	if axes.contains(LockAxis::TranslationZ) {
		bits |= PxRigidDynamicLockFlag::LockLinearZ as u8;
	}
	if axes.contains(LockAxis::RotationX) {
		bits |= PxRigidDynamicLockFlag::LockAngularX as u8;
	}
	if axes.contains(LockAxis::RotationY) {
		bits |= PxRigidDynamicLockFlag::LockAngularY as u8;
	}
	if axes.contains(LockAxis::RotationZ) {
		bits |= PxRigidDynamicLockFlag::LockAngularZ as u8;
	}
	PxRigidDynamicLockFlags::from_bits_truncate(bits)
}

fn axis_to_x_quat(axis: MVec3<f32>) -> MQuat<f32> {
	let a = axis.normalize();
	let x = MVec3::new(1.0, 0.0, 0.0);
	let dot = x.dot(&a);
	if dot > 0.9999 {
		MQuat::IDENTITY
	} else if dot < -0.9999 {
		MQuat::new(0.0, 0.0, 1.0, 0.0)
	} else {
		let c = x.cross(&a);
		MQuat::new(c.x, c.y, c.z, 1.0 + dot).normalize()
	}
}

// Custom simulation filter shader (layer/mask + CCD + trigger + contact events)

unsafe extern "C" fn mochi_filter_shader(info: *mut FilterShaderCallbackInfo) -> PxFilterFlags {
	let info = unsafe { &*info };
	let f0 = info.filterData0;
	let f1 = info.filterData1;

	// word0 = layer bits, word1 = mask bits, word2 = flags (bit 0: is_trigger, bit 1: use_ccd)
	if (f0.word0 & f1.word1) == 0 || (f1.word0 & f0.word1) == 0 {
		return PxFilterFlags::from_bits_truncate(PxFilterFlag::Suppress as u16);
	}

	let is_trigger = ((f0.word2 | f1.word2) & 1) != 0;
	if is_trigger {
		unsafe {
			*info.pairFlags = PxPairFlags::from_bits_truncate(
				(PxPairFlag::TriggerDefault as u16) | (PxPairFlag::NotifyTouchFound as u16) | (PxPairFlag::NotifyTouchLost as u16),
			);
		}
		return PxFilterFlags::from_bits_truncate(PxFilterFlag::Default as u16);
	}

	let mut pf = (PxPairFlag::ContactDefault as u16) | (PxPairFlag::NotifyTouchFound as u16) | (PxPairFlag::NotifyTouchLost as u16);
	if ((f0.word2 | f1.word2) & 2) != 0 {
		pf |= PxPairFlag::DetectCcdContact as u16;
	}
	unsafe {
		*info.pairFlags = PxPairFlags::from_bits_truncate(pf);
	}
	PxFilterFlags::from_bits_truncate(PxFilterFlag::Default as u16)
}

// Simulation event callbacks

struct EventSink {
	events: Mutex<Vec<PhysicsEvent>>,
}

unsafe extern "C" fn on_contact_callback(
	user_data: *mut c_void,
	header: *const PxContactPairHeader,
	pairs: *const PxContactPair,
	nb_pairs: u32,
) {
	if user_data.is_null() || header.is_null() || pairs.is_null() || nb_pairs == 0 {
		return;
	}
	let sink = unsafe { &*(user_data as *const EventSink) };
	let hdr = unsafe { &*header };
	let a0 = hdr.actors[0];
	let a1 = hdr.actors[1];
	if a0.is_null() || a1.is_null() {
		return;
	}
	let id_a = unsafe { (*a0).userData as usize as u32 };
	let id_b = unsafe { (*a1).userData as usize as u32 };
	if id_a == 0 || id_b == 0 {
		return;
	}
	let body_a = BodyHandle(id_a);
	let body_b = BodyHandle(id_b);

	let slice = unsafe { std::slice::from_raw_parts(pairs, nb_pairs as usize) };
	let Ok(mut evs) = sink.events.lock() else {
		return;
	};
	for p in slice {
		let bits = p.events.bits();
		if (bits & (PxPairFlag::NotifyTouchFound as u16)) != 0 {
			evs.push(PhysicsEvent::CollisionEnter { body_a, body_b });
		}
		if (bits & (PxPairFlag::NotifyTouchLost as u16)) != 0 {
			evs.push(PhysicsEvent::CollisionExit { body_a, body_b });
		}
	}
}

unsafe extern "C" fn on_trigger_callback(user_data: *mut c_void, pairs: *const PxTriggerPair, count: u32) {
	if user_data.is_null() || pairs.is_null() || count == 0 {
		return;
	}
	let sink = unsafe { &*(user_data as *const EventSink) };
	let slice = unsafe { std::slice::from_raw_parts(pairs, count as usize) };
	let Ok(mut evs) = sink.events.lock() else {
		return;
	};
	for p in slice {
		if p.triggerActor.is_null() || p.otherActor.is_null() {
			continue;
		}
		let id_a = unsafe { (*p.triggerActor).userData as usize as u32 };
		let id_b = unsafe { (*p.otherActor).userData as usize as u32 };
		if id_a == 0 || id_b == 0 {
			continue;
		}
		let body_a = BodyHandle(id_a);
		let body_b = BodyHandle(id_b);
		if p.status == PxPairFlag::NotifyTouchFound {
			evs.push(PhysicsEvent::TriggerEnter { body_a, body_b });
		} else if p.status == PxPairFlag::NotifyTouchLost {
			evs.push(PhysicsEvent::TriggerExit { body_a, body_b });
		}
	}
}

// Query pre-filter callback (layer mask + optional ignore_body)

struct QueryFilterCtx {
	mask: u32,
	ignore_actor: *const PxRigidActor,
	allow_triggers: bool,
	touch_all: bool,
}

unsafe extern "C" fn query_pre_filter(
	actor: *const PxRigidActor,
	_filter_data: *const PxFilterData,
	shape: *const PxShape,
	_hit_flags: u32,
	user_data: *const c_void,
) -> PxQueryHitType {
	if user_data.is_null() || actor.is_null() || shape.is_null() {
		return PxQueryHitType::None;
	}
	let ctx = unsafe { &*(user_data as *const QueryFilterCtx) };
	if !ctx.ignore_actor.is_null() && actor == ctx.ignore_actor {
		return PxQueryHitType::None;
	}
	let sfd = unsafe { PxShape_getQueryFilterData(shape) };
	if !ctx.allow_triggers && (sfd.word2 & 1) != 0 {
		return PxQueryHitType::None;
	}
	if (sfd.word0 & ctx.mask) == 0 {
		return PxQueryHitType::None;
	}
	if ctx.touch_all {
		PxQueryHitType::Touch
	} else {
		PxQueryHitType::Block
	}
}

unsafe extern "C" fn collect_raycast_touches(buffer: *const PxRaycastHit, nb_hits: u32, user_data: *mut c_void) -> bool {
	if buffer.is_null() || user_data.is_null() || nb_hits == 0 {
		return true;
	}
	let out = unsafe { &mut *(user_data as *mut Vec<RaycastHit>) };
	let slice = unsafe { std::slice::from_raw_parts(buffer, nb_hits as usize) };
	for h in slice {
		let body_id = if !h.actor.is_null() {
			unsafe { (*h.actor).userData as usize as u32 }
		} else {
			0
		};
		let col_id = if !h.shape.is_null() {
			unsafe { (*h.shape).userData as usize as u32 }
		} else {
			0
		};
		out.push(RaycastHit {
			body: if body_id != 0 { BodyHandle(body_id) } else { BodyHandle::INVALID },
			collider: if col_id != 0 {
				ColliderHandle(col_id)
			} else {
				ColliderHandle::INVALID
			},
			point: from_px_vec3(h.position),
			normal: from_px_vec3(h.normal),
			distance: h.distance,
		});
	}
	true
}

unsafe extern "C" fn collect_overlap_touches(buffer: *const PxOverlapHit, nb_hits: u32, user_data: *mut c_void) -> bool {
	if buffer.is_null() || user_data.is_null() || nb_hits == 0 {
		return true;
	}
	let out = unsafe { &mut *(user_data as *mut Vec<BodyHandle>) };
	let slice = unsafe { std::slice::from_raw_parts(buffer, nb_hits as usize) };
	for h in slice {
		if !h.actor.is_null() {
			let body_id = unsafe { (*h.actor).userData as usize as u32 };
			if body_id != 0 {
				let bh = BodyHandle(body_id);
				if !out.contains(&bh) {
					out.push(bh);
				}
			}
		}
	}
	true
}

unsafe extern "C" fn noop_finalize(_user_data: *mut c_void) {}

// Backend & World structs

#[derive(Default)]
pub struct PhysXBackend;

impl PhysXBackend {
	pub fn create_world_with_threads(&self, config: &PhysicsConfig, threads: usize) -> PhiResult<Box<dyn PhiWorld>> {
		let world = PhysXWorld::new_with_threads(config, Some(threads))?;
		Ok(Box::new(world))
	}
}

impl PhiBackend for PhysXBackend {
	fn name(&self) -> &'static str {
		"physx"
	}

	fn create_world(&self, config: &PhysicsConfig) -> PhiResult<Box<dyn PhiWorld>> {
		let world = PhysXWorld::new_with_threads(config, None)?;
		Ok(Box::new(world))
	}
}

struct BodyRecord {
	actor: *mut PxRigidActor,
	body_type: BodyType,
	mass: f32,
	use_ccd: bool,
	shapes: Vec<(ColliderHandle, *mut PxShape)>,
}

pub struct PhysXWorld {
	physics: *mut PxPhysics,
	dispatcher: *mut PxDefaultCpuDispatcher,
	scene: *mut PxScene,
	event_cb: *mut PxSimulationEventCallback,
	event_sink: Box<EventSink>,
	gravity: MVec3<f32>,
	pos_iters: u32,
	vel_iters: u32,
	next_body_id: u32,
	next_collider_id: u32,
	next_joint_id: u32,
	bodies: HashMap<BodyHandle, BodyRecord>,
	collider_to_body: HashMap<ColliderHandle, (BodyHandle, *mut PxShape)>,
	joints: HashMap<JointHandle, *mut PxJoint>,
	materials: Vec<*mut PxMaterial>,
	convex_meshes: Vec<*mut PxConvexMesh>,
	triangle_meshes: Vec<*mut PxTriangleMesh>,
	manifolds: Vec<ContactManifold>,
}

unsafe impl Send for PhysXWorld {}
unsafe impl Sync for PhysXWorld {}

impl PhysXWorld {
	pub fn new(config: &PhysicsConfig) -> PhiResult<Self> {
		Self::new_with_threads(config, None)
	}

	pub fn new_with_threads(config: &PhysicsConfig, threads: Option<usize>) -> PhiResult<Self> {
		let rt = physx_runtime()?;
		let physics = rt.physics;

		let num_threads = threads.unwrap_or_else(|| std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4));
		// PhysX PxDefaultCpuDispatcherCreate(0) runs strictly single-threaded on the calling thread;
		// N > 0 spawns N worker threads (for total concurrency = N).
		let px_workers = if num_threads <= 1 { 0 } else { num_threads as u32 };

		unsafe {
			let dispatcher = phys_PxDefaultCpuDispatcherCreate(px_workers, null_mut(), PxDefaultCpuDispatcherWaitForWorkMode::WaitForWork, 0);
			if dispatcher.is_null() {
				return Err(PhiError::SimulationError("PxDefaultCpuDispatcherCreate failed".into()));
			}

			let scale = PxPhysics_getTolerancesScale(physics);
			let mut desc = PxSceneDesc_new(scale);
			desc.gravity = to_px_vec3(config.gravity);
			desc.cpuDispatcher = dispatcher as *mut PxCpuDispatcher;
			desc.flags = PxSceneFlags::from_bits_truncate(
				(PxSceneFlag::EnableCcd as u32) | (PxSceneFlag::EnablePcm as u32) | (PxSceneFlag::EnableStabilization as u32),
			);
			desc.solverType = PxSolverType::Tgs;
			desc.ccdMaxPasses = 1;
			enable_custom_filter_shader(&mut desc, mochi_filter_shader, 0);

			let event_sink = Box::new(EventSink {
				events: Mutex::new(Vec::new()),
			});
			let sink_ptr = (&*event_sink as *const EventSink) as *mut c_void;
			let cb_info = SimulationEventCallbackInfo {
				collision_callback: Some(on_contact_callback),
				collision_user_data: sink_ptr,
				trigger_callback: Some(on_trigger_callback),
				trigger_user_data: sink_ptr,
				..Default::default()
			};
			let event_cb = create_simulation_event_callbacks(&cb_info);
			desc.simulationEventCallback = event_cb;

			let scene = PxPhysics_createScene_mut(physics, &desc);
			if scene.is_null() {
				destroy_simulation_event_callbacks(event_cb);
				PxDefaultCpuDispatcher_release_mut(dispatcher);
				return Err(PhiError::SimulationError("PxPhysics_createScene failed".into()));
			}

			// Map Mochi config iteration counts cleanly (PhysX default: 4 pos, 1 vel).
			let pos_iters = config.position_iterations.max(1);
			let vel_iters = config.velocity_iterations.clamp(1, 4);

			Ok(Self {
				physics,
				dispatcher,
				scene,
				event_cb,
				event_sink,
				gravity: config.gravity,
				pos_iters,
				vel_iters,
				next_body_id: 1,
				next_collider_id: 1,
				next_joint_id: 1,
				bodies: HashMap::new(),
				collider_to_body: HashMap::new(),
				joints: HashMap::new(),
				materials: Vec::new(),
				convex_meshes: Vec::new(),
				triangle_meshes: Vec::new(),
				manifolds: Vec::new(),
			})
		}
	}

	fn cook_convex_mesh(&mut self, pts: &[PxVec3]) -> PhiResult<*mut PxConvexMesh> {
		if pts.len() < 4 {
			return Err(PhiError::InvalidShape("ConvexHull needs at least 4 vertices".into()));
		}
		unsafe {
			let scale = PxPhysics_getTolerancesScale(self.physics);
			let params = PxCookingParams_new(scale);
			let mut desc = PxConvexMeshDesc_new();
			desc.points.count = pts.len() as u32;
			desc.points.stride = std::mem::size_of::<PxVec3>() as u32;
			desc.points.data = pts.as_ptr() as *const c_void;
			desc.flags = PxConvexFlags::from_bits_truncate(PxConvexFlag::ComputeConvex as u16);

			let mut res = PxConvexMeshCookingResult::Success;
			let mesh = phys_PxCreateConvexMesh(&params, &desc, PxPhysics_getPhysicsInsertionCallback_mut(self.physics), &mut res);
			if mesh.is_null() {
				return Err(PhiError::InvalidShape(format!("PhysX convex mesh cooking failed: {res:?}")));
			}
			self.convex_meshes.push(mesh);
			Ok(mesh)
		}
	}

	fn cook_triangle_mesh(&mut self, vertices: &[MVec3<f32>], indices: &[u32]) -> PhiResult<*mut PxTriangleMesh> {
		if vertices.len() < 3 || indices.len() < 3 {
			return Err(PhiError::InvalidShape("TriMesh needs at least 1 triangle".into()));
		}
		let pts: Vec<PxVec3> = vertices.iter().copied().map(to_px_vec3).collect();
		unsafe {
			let scale = PxPhysics_getTolerancesScale(self.physics);
			let params = PxCookingParams_new(scale);
			let mut desc = PxTriangleMeshDesc_new();
			desc.points.count = pts.len() as u32;
			desc.points.stride = std::mem::size_of::<PxVec3>() as u32;
			desc.points.data = pts.as_ptr() as *const c_void;
			desc.triangles.count = (indices.len() / 3) as u32;
			desc.triangles.stride = (3 * std::mem::size_of::<u32>()) as u32;
			desc.triangles.data = indices.as_ptr() as *const c_void;

			let mut res = PxTriangleMeshCookingResult::Success;
			let mesh = phys_PxCreateTriangleMesh(&params, &desc, PxPhysics_getPhysicsInsertionCallback_mut(self.physics), &mut res);
			if mesh.is_null() {
				return Err(PhiError::InvalidShape(format!("PhysX triangle mesh cooking failed: {res:?}")));
			}
			self.triangle_meshes.push(mesh);
			Ok(mesh)
		}
	}

	fn create_shape_for_collider(&mut self, def: &ColliderDef, use_ccd: bool, collider_handle: ColliderHandle) -> PhiResult<*mut PxShape> {
		unsafe {
			let mat = PxPhysics_createMaterial_mut(
				self.physics,
				def.material.friction.max(0.0),
				def.material.friction.max(0.0),
				def.material.restitution.clamp(0.0, 1.0),
			);
			if mat.is_null() {
				return Err(PhiError::SimulationError("PxPhysics_createMaterial failed".into()));
			}
			self.materials.push(mat);

			let shape_flags = if def.is_trigger {
				PxShapeFlags::from_bits_truncate((PxShapeFlag::TriggerShape as u8) | (PxShapeFlag::SceneQueryShape as u8))
			} else {
				PxShapeFlags::from_bits_truncate((PxShapeFlag::SimulationShape as u8) | (PxShapeFlag::SceneQueryShape as u8))
			};

			let mut extra_rot = MQuat::IDENTITY;
			let shape: *mut PxShape = match &def.shape {
				ColliderShape::Sphere { radius } => {
					let g = PxSphereGeometry_new(radius.max(0.005));
					PxPhysics_createShape_mut(self.physics, &g as *const _ as *const PxGeometry, mat, true, shape_flags)
				}
				ColliderShape::Box { half_extents } => {
					let g = PxBoxGeometry_new(half_extents.x.max(0.005), half_extents.y.max(0.005), half_extents.z.max(0.005));
					PxPhysics_createShape_mut(self.physics, &g as *const _ as *const PxGeometry, mat, true, shape_flags)
				}
				ColliderShape::Capsule { radius, height } => {
					extra_rot = capsule_y_to_x_quat();
					let g = PxCapsuleGeometry_new(radius.max(0.005), (height * 0.5).max(0.005));
					PxPhysics_createShape_mut(self.physics, &g as *const _ as *const PxGeometry, mat, true, shape_flags)
				}
				ColliderShape::Cylinder { radius, height } => {
					let r = radius.max(0.005);
					let hh = (height * 0.5).max(0.005);
					let segs = 16usize;
					let mut pts = Vec::with_capacity(segs * 2);
					for i in 0..segs {
						let a = (i as f32) * std::f32::consts::TAU / (segs as f32);
						let (s, c) = a.sin_cos();
						pts.push(PxVec3 {
							x: c * r,
							y: -hh,
							z: s * r,
						});
						pts.push(PxVec3 { x: c * r, y: hh, z: s * r });
					}
					let mesh = self.cook_convex_mesh(&pts)?;
					let scale = PxMeshScale {
						scale: PxVec3 { x: 1.0, y: 1.0, z: 1.0 },
						rotation: PxQuat {
							x: 0.0,
							y: 0.0,
							z: 0.0,
							w: 1.0,
						},
					};
					let g = PxConvexMeshGeometry_new(mesh, &scale, PxConvexMeshGeometryFlags::empty());
					PxPhysics_createShape_mut(self.physics, &g as *const _ as *const PxGeometry, mat, true, shape_flags)
				}
				ColliderShape::ConvexHull { vertices } => {
					let pts: Vec<PxVec3> = vertices.iter().copied().map(to_px_vec3).collect();
					let mesh = self.cook_convex_mesh(&pts)?;
					let scale = PxMeshScale {
						scale: PxVec3 { x: 1.0, y: 1.0, z: 1.0 },
						rotation: PxQuat {
							x: 0.0,
							y: 0.0,
							z: 0.0,
							w: 1.0,
						},
					};
					let g = PxConvexMeshGeometry_new(mesh, &scale, PxConvexMeshGeometryFlags::empty());
					PxPhysics_createShape_mut(self.physics, &g as *const _ as *const PxGeometry, mat, true, shape_flags)
				}
				ColliderShape::TriMesh { vertices, indices } => {
					let mesh = self.cook_triangle_mesh(vertices, indices)?;
					let scale = PxMeshScale {
						scale: PxVec3 { x: 1.0, y: 1.0, z: 1.0 },
						rotation: PxQuat {
							x: 0.0,
							y: 0.0,
							z: 0.0,
							w: 1.0,
						},
					};
					let g = PxTriangleMeshGeometry_new(mesh, &scale, PxMeshGeometryFlags::empty());
					PxPhysics_createShape_mut(self.physics, &g as *const _ as *const PxGeometry, mat, true, shape_flags)
				}
			};

			if shape.is_null() {
				return Err(PhiError::InvalidShape("PxPhysics_createShape returned null".into()));
			}

			let local_rot = (def.offset_rotation * extra_rot).normalize();
			let local_pose = to_px_transform(def.offset_position, local_rot);
			PxShape_setLocalPose_mut(shape, &local_pose);

			let w2 = (if def.is_trigger { 1 } else { 0 }) | (if use_ccd { 2 } else { 0 });
			let fd = PxFilterData_new_2(def.filter.layer, def.filter.mask, w2, 0);
			PxShape_setSimulationFilterData_mut(shape, &fd);
			PxShape_setQueryFilterData_mut(shape, &fd);
			(*shape).userData = collider_handle.0 as usize as *mut c_void;

			Ok(shape)
		}
	}

	fn get_actor(&self, handle: BodyHandle) -> PhiResult<(*mut PxRigidActor, BodyType)> {
		self
			.bodies
			.get(&handle)
			.map(|r| (r.actor, r.body_type))
			.ok_or(PhiError::BodyNotFound(handle))
	}

	fn sweep_geometry_filtered(
		&self,
		geom: *const PxGeometry,
		pose: PxTransform,
		direction: MVec3<f32>,
		max_distance: f32,
		mask: u32,
		ignore_body: Option<BodyHandle>,
	) -> Option<SweepHit> {
		if !max_distance.is_finite() || max_distance <= 0.0 || mask == 0 {
			return None;
		}
		let dir_len = direction.length();
		if !dir_len.is_finite() || dir_len <= 1e-6 {
			return None;
		}
		let dir = to_px_vec3(direction / dir_len);
		let ignore_actor = ignore_body
			.and_then(|bh| self.bodies.get(&bh))
			.map(|r| r.actor as *const PxRigidActor)
			.unwrap_or(null());

		let mut ctx = QueryFilterCtx {
			mask,
			ignore_actor,
			allow_triggers: false,
			touch_all: false,
		};

		unsafe {
			let _simd = PxSimdGuard::enter();
			let filter_cb = create_raycast_filter_callback_func(query_pre_filter, (&mut ctx as *mut QueryFilterCtx) as *mut c_void);
			let sweep_buf = create_sweep_buffer();
			let qfd = PxQueryFilterData_new_2(PxQueryFlags::from_bits_truncate(
				(PxQueryFlag::Static as u16) | (PxQueryFlag::Dynamic as u16) | (PxQueryFlag::Prefilter as u16),
			));
			let hit_flags =
				PxHitFlags::from_bits_truncate((PxHitFlag::Position as u16) | (PxHitFlag::Normal as u16) | (PxHitFlag::PreciseSweep as u16));

			let hit = PxSceneQuerySystemBase_sweep(
				self.scene as *const PxSceneQuerySystemBase,
				geom,
				&pose,
				&dir,
				max_distance,
				sweep_buf,
				hit_flags,
				&qfd,
				filter_cb,
				null(),
				0.0,
				PxGeometryQueryFlags::empty(),
			);

			let result = if hit && (*sweep_buf).hasBlock {
				let blk = (*sweep_buf).block;
				let body_id = if !blk.actor.is_null() {
					(*blk.actor).userData as usize as u32
				} else {
					0
				};
				let col_id = if !blk.shape.is_null() {
					(*blk.shape).userData as usize as u32
				} else {
					0
				};
				Some(SweepHit {
					body: if body_id != 0 { BodyHandle(body_id) } else { BodyHandle::INVALID },
					collider: if col_id != 0 {
						ColliderHandle(col_id)
					} else {
						ColliderHandle::INVALID
					},
					point: from_px_vec3(blk.position),
					normal: from_px_vec3(blk.normal),
					distance: blk.distance,
				})
			} else {
				None
			};

			delete_sweep_callback(sweep_buf);
			PxQueryFilterCallback_delete(filter_cb);
			result
		}
	}
}

impl Drop for PhysXWorld {
	fn drop(&mut self) {
		unsafe {
			for (_, j) in self.joints.drain() {
				PxJoint_release_mut(j);
			}
			for (_, rec) in self.bodies.drain() {
				for (_, s) in rec.shapes {
					PxRigidActor_detachShape_mut(rec.actor, s, false);
					PxShape_release_mut(s);
				}
				PxScene_removeActor_mut(self.scene, rec.actor as *mut PxActor, false);
				PxActor_release_mut(rec.actor as *mut PxActor);
			}
			PxScene_release_mut(self.scene);
			destroy_simulation_event_callbacks(self.event_cb);
			PxDefaultCpuDispatcher_release_mut(self.dispatcher);
			for m in self.materials.drain(..) {
				PxBase_release_mut(m as *mut PxBase);
			}
			for cm in self.convex_meshes.drain(..) {
				PxConvexMesh_release_mut(cm);
			}
			for tm in self.triangle_meshes.drain(..) {
				PxTriangleMesh_release_mut(tm);
			}
		}
	}
}

impl PhiWorld for PhysXWorld {
	fn step(&mut self, dt: f32) {
		if dt <= 0.0 || !dt.is_finite() {
			return;
		}
		unsafe {
			PxScene_simulate_mut(self.scene, dt, null_mut(), null_mut(), 0, true);
			PxScene_fetchResults_mut(self.scene, true, null_mut());
		}
	}

	fn gravity(&self) -> MVec3<f32> {
		self.gravity
	}

	fn set_gravity(&mut self, gravity: MVec3<f32>) {
		self.gravity = gravity;
		let g = to_px_vec3(gravity);
		unsafe {
			PxScene_setGravity_mut(self.scene, &g);
		}
	}

	fn create_body(&mut self, def: &BodyDef) -> PhiResult<BodyHandle> {
		let handle = BodyHandle(self.next_body_id);
		self.next_body_id += 1;
		let pose = to_px_transform(def.position, def.rotation);

		unsafe {
			let actor: *mut PxRigidActor = match def.body_type {
				BodyType::Static => {
					let a = PxPhysics_createRigidStatic_mut(self.physics, &pose);
					if a.is_null() {
						return Err(PhiError::SimulationError("createRigidStatic failed".into()));
					}
					a as *mut PxRigidActor
				}
				BodyType::Dynamic | BodyType::Kinematic => {
					let dyn_a = PxPhysics_createRigidDynamic_mut(self.physics, &pose);
					if dyn_a.is_null() {
						return Err(PhiError::SimulationError("createRigidDynamic failed".into()));
					}
					let rb = dyn_a as *mut PxRigidBody;
					PxRigidBody_setMass_mut(rb, def.mass.max(0.001));
					PxRigidBody_setLinearDamping_mut(rb, def.linear_damping.max(0.0));
					PxRigidBody_setAngularDamping_mut(rb, def.angular_damping.max(0.0));
					if def.body_type == BodyType::Kinematic {
						PxRigidBody_setRigidBodyFlag_mut(rb, PxRigidBodyFlag::Kinematic, true);
					} else {
						if def.use_ccd {
							PxRigidBody_setRigidBodyFlag_mut(rb, PxRigidBodyFlag::EnableCcd, true);
						}
						let lv = to_px_vec3(def.linear_velocity);
						let av = to_px_vec3(def.angular_velocity);
						PxRigidDynamic_setLinearVelocity_mut(dyn_a, &lv, true);
						PxRigidDynamic_setAngularVelocity_mut(dyn_a, &av, true);
						if !def.can_sleep {
							PxRigidDynamic_setSleepThreshold_mut(dyn_a, 0.0);
						}
					}
					if def.gravity_scale == 0.0 {
						PxActor_setActorFlag_mut(dyn_a as *mut PxActor, PxActorFlag::DisableGravity, true);
					}
					let locks = lock_axes_to_px(def.lock_axes);
					if !locks.is_empty() {
						PxRigidDynamic_setRigidDynamicLockFlags_mut(dyn_a, locks);
					}
					PxRigidDynamic_setSolverIterationCounts_mut(dyn_a, self.pos_iters, self.vel_iters);
					dyn_a as *mut PxRigidActor
				}
			};

			(*actor).userData = handle.0 as usize as *mut c_void;
			PxScene_addActor_mut(self.scene, actor as *mut PxActor, null());

			self.bodies.insert(
				handle,
				BodyRecord {
					actor,
					body_type: def.body_type,
					mass: def.mass.max(0.001),
					use_ccd: def.use_ccd,
					shapes: Vec::new(),
				},
			);
		}
		Ok(handle)
	}

	fn destroy_body(&mut self, handle: BodyHandle) -> PhiResult<()> {
		let rec = self.bodies.remove(&handle).ok_or(PhiError::BodyNotFound(handle))?;
		unsafe {
			for (ch, s) in rec.shapes {
				self.collider_to_body.remove(&ch);
				PxRigidActor_detachShape_mut(rec.actor, s, true);
				PxShape_release_mut(s);
			}
			PxScene_removeActor_mut(self.scene, rec.actor as *mut PxActor, true);
			PxActor_release_mut(rec.actor as *mut PxActor);
		}
		Ok(())
	}

	fn is_body_valid(&self, handle: BodyHandle) -> bool {
		self.bodies.contains_key(&handle)
	}

	fn wake_body(&mut self, handle: BodyHandle) -> PhiResult<()> {
		let (actor, bt) = self.get_actor(handle)?;
		if bt == BodyType::Dynamic {
			unsafe {
				PxRigidDynamic_wakeUp_mut(actor as *mut PxRigidDynamic);
			}
		}
		Ok(())
	}

	fn is_body_sleeping(&self, handle: BodyHandle) -> PhiResult<bool> {
		let (actor, bt) = self.get_actor(handle)?;
		if bt == BodyType::Dynamic {
			Ok(unsafe { PxRigidDynamic_isSleeping(actor as *const PxRigidDynamic) })
		} else {
			Ok(true)
		}
	}

	fn body_transform(&self, handle: BodyHandle) -> PhiResult<(MVec3<f32>, MQuat<f32>)> {
		let (actor, _) = self.get_actor(handle)?;
		let pose = unsafe { PxRigidActor_getGlobalPose(actor) };
		Ok((from_px_vec3(pose.p), from_px_quat(pose.q)))
	}

	fn set_body_transform(&mut self, handle: BodyHandle, pos: MVec3<f32>, rot: MQuat<f32>) -> PhiResult<()> {
		let (actor, bt) = self.get_actor(handle)?;
		let pose = to_px_transform(pos, rot);
		unsafe {
			if bt == BodyType::Kinematic {
				PxRigidDynamic_setKinematicTarget_mut(actor as *mut PxRigidDynamic, &pose);
			} else {
				PxRigidActor_setGlobalPose_mut(actor, &pose, true);
			}
		}
		Ok(())
	}

	fn body_velocity(&self, handle: BodyHandle) -> PhiResult<(MVec3<f32>, MVec3<f32>)> {
		let (actor, bt) = self.get_actor(handle)?;
		if bt == BodyType::Static {
			return Ok((MVec3::ZERO, MVec3::ZERO));
		}
		unsafe {
			let d = actor as *const PxRigidDynamic;
			Ok((
				from_px_vec3(PxRigidDynamic_getLinearVelocity(d)),
				from_px_vec3(PxRigidDynamic_getAngularVelocity(d)),
			))
		}
	}

	fn set_body_velocity(&mut self, handle: BodyHandle, linear: MVec3<f32>, angular: MVec3<f32>) -> PhiResult<()> {
		let (actor, bt) = self.get_actor(handle)?;
		if bt != BodyType::Dynamic {
			return Ok(());
		}
		let lv = to_px_vec3(linear);
		let av = to_px_vec3(angular);
		unsafe {
			let d = actor as *mut PxRigidDynamic;
			PxRigidDynamic_setLinearVelocity_mut(d, &lv, true);
			PxRigidDynamic_setAngularVelocity_mut(d, &av, true);
		}
		Ok(())
	}

	fn apply_force(&mut self, handle: BodyHandle, force: MVec3<f32>) -> PhiResult<()> {
		let (actor, bt) = self.get_actor(handle)?;
		if bt == BodyType::Dynamic {
			let f = to_px_vec3(force);
			unsafe {
				PxRigidBody_addForce_mut(actor as *mut PxRigidBody, &f, PxForceMode::Force, true);
			}
		}
		Ok(())
	}

	fn apply_impulse(&mut self, handle: BodyHandle, impulse: MVec3<f32>) -> PhiResult<()> {
		let (actor, bt) = self.get_actor(handle)?;
		if bt == BodyType::Dynamic {
			let imp = to_px_vec3(impulse);
			unsafe {
				PxRigidBody_addForce_mut(actor as *mut PxRigidBody, &imp, PxForceMode::Impulse, true);
			}
		}
		Ok(())
	}

	fn apply_torque(&mut self, handle: BodyHandle, torque: MVec3<f32>) -> PhiResult<()> {
		let (actor, bt) = self.get_actor(handle)?;
		if bt == BodyType::Dynamic {
			let t = to_px_vec3(torque);
			unsafe {
				PxRigidBody_addTorque_mut(actor as *mut PxRigidBody, &t, PxForceMode::Force, true);
			}
		}
		Ok(())
	}

	fn apply_force_at_point(&mut self, handle: BodyHandle, force: MVec3<f32>, point: MVec3<f32>) -> PhiResult<()> {
		let (actor, bt) = self.get_actor(handle)?;
		if bt == BodyType::Dynamic {
			let f = to_px_vec3(force);
			let p = to_px_vec3(point);
			unsafe {
				PxRigidBodyExt_addForceAtPos(actor as *mut PxRigidBody, &f, &p, PxForceMode::Force, true);
			}
		}
		Ok(())
	}

	fn apply_impulse_at_point(&mut self, handle: BodyHandle, impulse: MVec3<f32>, point: MVec3<f32>) -> PhiResult<()> {
		let (actor, bt) = self.get_actor(handle)?;
		if bt == BodyType::Dynamic {
			let imp = to_px_vec3(impulse);
			let p = to_px_vec3(point);
			unsafe {
				PxRigidBodyExt_addForceAtPos(actor as *mut PxRigidBody, &imp, &p, PxForceMode::Impulse, true);
			}
		}
		Ok(())
	}

	fn add_collider(&mut self, body: BodyHandle, def: &ColliderDef) -> PhiResult<ColliderHandle> {
		let (actor, bt, mass, use_ccd) = {
			let rec = self.bodies.get(&body).ok_or(PhiError::BodyNotFound(body))?;
			(rec.actor, rec.body_type, rec.mass, rec.use_ccd)
		};

		let ch = ColliderHandle(self.next_collider_id);
		self.next_collider_id += 1;

		let shape = self.create_shape_for_collider(def, use_ccd, ch)?;
		unsafe {
			PxRigidActor_attachShape_mut(actor, shape);
			if bt == BodyType::Dynamic && !def.is_trigger {
				PxRigidBodyExt_setMassAndUpdateInertia_1(actor as *mut PxRigidBody, mass, null(), false);
			}
		}

		if let Some(rec) = self.bodies.get_mut(&body) {
			rec.shapes.push((ch, shape));
		}
		self.collider_to_body.insert(ch, (body, shape));
		Ok(ch)
	}

	fn remove_collider(&mut self, collider: ColliderHandle) -> PhiResult<()> {
		let (body, shape) = self
			.collider_to_body
			.remove(&collider)
			.ok_or(PhiError::ColliderNotFound(collider))?;
		if let Some(rec) = self.bodies.get_mut(&body) {
			rec.shapes.retain(|(ch, _)| *ch != collider);
			unsafe {
				PxRigidActor_detachShape_mut(rec.actor, shape, true);
				PxShape_release_mut(shape);
			}
		}
		Ok(())
	}

	fn add_distance_joint(&mut self, def: &DistanceJointDef) -> PhiResult<JointHandle> {
		let (a0, _) = self.get_actor(def.body_a)?;
		let (a1, _) = self.get_actor(def.body_b)?;
		let f0 = to_px_transform(def.local_anchor_a, MQuat::IDENTITY);
		let f1 = to_px_transform(def.local_anchor_b, MQuat::IDENTITY);
		unsafe {
			let j = phys_PxDistanceJointCreate(self.physics, a0, &f0, a1, &f1);
			if j.is_null() {
				return Err(PhiError::SimulationError("PxDistanceJointCreate failed".into()));
			}
			let dist = def.target_distance.max(0.0);
			PxDistanceJoint_setMinDistance_mut(j, dist);
			PxDistanceJoint_setMaxDistance_mut(j, dist);
			PxDistanceJoint_setDistanceJointFlags_mut(
				j,
				PxDistanceJointFlags::from_bits_truncate(
					(PxDistanceJointFlag::MinDistanceEnabled as u16) | (PxDistanceJointFlag::MaxDistanceEnabled as u16),
				),
			);
			let jh = JointHandle(self.next_joint_id);
			self.next_joint_id += 1;
			self.joints.insert(jh, j as *mut PxJoint);
			Ok(jh)
		}
	}

	fn add_revolute_joint(&mut self, def: &RevoluteJointDef) -> PhiResult<JointHandle> {
		let (a0, _) = self.get_actor(def.body_a)?;
		let (a1, _) = self.get_actor(def.body_b)?;
		let q = axis_to_x_quat(def.local_axis_a);
		let f0 = to_px_transform(def.local_anchor_a, q);
		let f1 = to_px_transform(def.local_anchor_b, q);
		unsafe {
			let j = phys_PxRevoluteJointCreate(self.physics, a0, &f0, a1, &f1);
			if j.is_null() {
				return Err(PhiError::SimulationError("PxRevoluteJointCreate failed".into()));
			}
			if def.enable_limits {
				let lim = PxJointAngularLimitPair_new(def.lower_angle_rad, def.upper_angle_rad, -1.0);
				PxRevoluteJoint_setLimit_mut(j, &lim);
				PxRevoluteJoint_setRevoluteJointFlag_mut(j, PxRevoluteJointFlag::LimitEnabled, true);
			}
			let jh = JointHandle(self.next_joint_id);
			self.next_joint_id += 1;
			self.joints.insert(jh, j as *mut PxJoint);
			Ok(jh)
		}
	}

	fn add_fixed_joint(&mut self, def: &FixedJointDef) -> PhiResult<JointHandle> {
		let (a0, _) = self.get_actor(def.body_a)?;
		let (a1, _) = self.get_actor(def.body_b)?;
		let f0 = to_px_transform(def.local_anchor_a, MQuat::IDENTITY);
		let f1 = to_px_transform(def.local_anchor_b, MQuat::IDENTITY);
		unsafe {
			let j = phys_PxFixedJointCreate(self.physics, a0, &f0, a1, &f1);
			if j.is_null() {
				return Err(PhiError::SimulationError("PxFixedJointCreate failed".into()));
			}
			let jh = JointHandle(self.next_joint_id);
			self.next_joint_id += 1;
			self.joints.insert(jh, j as *mut PxJoint);
			Ok(jh)
		}
	}

	fn add_spring_joint(&mut self, def: &SpringJointDef) -> PhiResult<JointHandle> {
		let (a0, _) = self.get_actor(def.body_a)?;
		let (a1, _) = self.get_actor(def.body_b)?;
		let f0 = to_px_transform(def.local_anchor_a, MQuat::IDENTITY);
		let f1 = to_px_transform(def.local_anchor_b, MQuat::IDENTITY);
		unsafe {
			let j = phys_PxDistanceJointCreate(self.physics, a0, &f0, a1, &f1);
			if j.is_null() {
				return Err(PhiError::SimulationError("PxDistanceJointCreate (spring) failed".into()));
			}
			PxDistanceJoint_setMinDistance_mut(j, def.rest_length.max(0.0));
			PxDistanceJoint_setMaxDistance_mut(j, def.rest_length.max(0.0));
			PxDistanceJoint_setStiffness_mut(j, def.stiffness.max(0.0));
			PxDistanceJoint_setDamping_mut(j, def.damping.max(0.0));
			PxDistanceJoint_setDistanceJointFlags_mut(
				j,
				PxDistanceJointFlags::from_bits_truncate(
					(PxDistanceJointFlag::MinDistanceEnabled as u16)
						| (PxDistanceJointFlag::MaxDistanceEnabled as u16)
						| (PxDistanceJointFlag::SpringEnabled as u16),
				),
			);
			let jh = JointHandle(self.next_joint_id);
			self.next_joint_id += 1;
			self.joints.insert(jh, j as *mut PxJoint);
			Ok(jh)
		}
	}

	fn remove_joint(&mut self, joint: JointHandle) -> PhiResult<()> {
		let j = self.joints.remove(&joint).ok_or(PhiError::JointNotFound(joint))?;
		unsafe {
			PxJoint_release_mut(j);
		}
		Ok(())
	}

	fn raycast(&self, ray: &Ray) -> Option<RaycastHit> {
		self.raycast_filtered(ray, None)
	}

	fn raycast_all(&self, ray: &Ray) -> Vec<RaycastHit> {
		let max_distance = ray.max_distance;
		let mask = ray.mask;
		if !max_distance.is_finite() || max_distance <= 0.0 || mask == 0 {
			return Vec::new();
		}
		let dir_len = ray.direction.length();
		if !dir_len.is_finite() || dir_len <= 1e-6 {
			return Vec::new();
		}
		let origin = to_px_vec3(ray.origin);
		let dir = to_px_vec3(ray.direction / dir_len);

		let mut ctx = QueryFilterCtx {
			mask,
			ignore_actor: null(),
			allow_triggers: false,
			touch_all: true,
		};
		let mut out: Vec<RaycastHit> = Vec::new();
		let mut touch_buf: Vec<PxRaycastHit> = unsafe { vec![std::mem::zeroed(); 64] };

		unsafe {
			let _simd = PxSimdGuard::enter();
			let filter_cb = create_raycast_filter_callback_func(query_pre_filter, (&mut ctx as *mut QueryFilterCtx) as *mut c_void);
			let ray_cb = create_raycast_callback(
				collect_raycast_touches,
				noop_finalize,
				touch_buf.as_mut_ptr(),
				touch_buf.len() as u32,
				(&mut out as *mut Vec<RaycastHit>) as *mut c_void,
			);
			let qfd = PxQueryFilterData_new_2(PxQueryFlags::from_bits_truncate(
				(PxQueryFlag::Static as u16) | (PxQueryFlag::Dynamic as u16) | (PxQueryFlag::Prefilter as u16),
			));
			let hit_flags = PxHitFlags::from_bits_truncate((PxHitFlag::Position as u16) | (PxHitFlag::Normal as u16));

			PxSceneQuerySystemBase_raycast(
				self.scene as *const PxSceneQuerySystemBase,
				&origin,
				&dir,
				max_distance,
				ray_cb,
				hit_flags,
				&qfd,
				filter_cb,
				null(),
				PxGeometryQueryFlags::empty(),
			);

			delete_raycast_callback(ray_cb);
			PxQueryFilterCallback_delete(filter_cb);
		}
		out.sort_by(|a, b| a.distance.total_cmp(&b.distance));
		out
	}

	fn raycast_filtered(&self, ray: &Ray, ignore_body: Option<BodyHandle>) -> Option<RaycastHit> {
		let max_distance = ray.max_distance;
		let mask = ray.mask;
		if !max_distance.is_finite() || max_distance <= 0.0 || mask == 0 {
			return None;
		}
		let dir_len = ray.direction.length();
		if !dir_len.is_finite() || dir_len <= 1e-6 {
			return None;
		}
		let origin = to_px_vec3(ray.origin);
		let dir = to_px_vec3(ray.direction / dir_len);
		let ignore_actor = ignore_body
			.and_then(|bh| self.bodies.get(&bh))
			.map(|r| r.actor as *const PxRigidActor)
			.unwrap_or(null());

		let mut ctx = QueryFilterCtx {
			mask,
			ignore_actor,
			allow_triggers: false,
			touch_all: false,
		};

		unsafe {
			let _simd = PxSimdGuard::enter();
			let filter_cb = create_raycast_filter_callback_func(query_pre_filter, (&mut ctx as *mut QueryFilterCtx) as *mut c_void);
			let ray_buf = create_raycast_buffer();
			let qfd = PxQueryFilterData_new_2(PxQueryFlags::from_bits_truncate(
				(PxQueryFlag::Static as u16) | (PxQueryFlag::Dynamic as u16) | (PxQueryFlag::Prefilter as u16),
			));
			let hit_flags = PxHitFlags::from_bits_truncate((PxHitFlag::Position as u16) | (PxHitFlag::Normal as u16));

			let hit = PxSceneQuerySystemBase_raycast(
				self.scene as *const PxSceneQuerySystemBase,
				&origin,
				&dir,
				max_distance,
				ray_buf,
				hit_flags,
				&qfd,
				filter_cb,
				null(),
				PxGeometryQueryFlags::empty(),
			);

			let result = if hit && (*ray_buf).hasBlock {
				let blk = (*ray_buf).block;
				let body_id = if !blk.actor.is_null() {
					(*blk.actor).userData as usize as u32
				} else {
					0
				};
				let col_id = if !blk.shape.is_null() {
					(*blk.shape).userData as usize as u32
				} else {
					0
				};
				Some(RaycastHit {
					body: if body_id != 0 { BodyHandle(body_id) } else { BodyHandle::INVALID },
					collider: if col_id != 0 {
						ColliderHandle(col_id)
					} else {
						ColliderHandle::INVALID
					},
					point: from_px_vec3(blk.position),
					normal: from_px_vec3(blk.normal),
					distance: blk.distance,
				})
			} else {
				None
			};

			delete_raycast_callback(ray_buf);
			PxQueryFilterCallback_delete(filter_cb);
			result
		}
	}

	fn sweep_sphere_filtered(
		&self,
		origin: MVec3<f32>,
		radius: f32,
		direction: MVec3<f32>,
		max_distance: f32,
		mask: u32,
		ignore_body: Option<BodyHandle>,
	) -> Option<SweepHit> {
		let g = unsafe { PxSphereGeometry_new(radius.max(0.005)) };
		let pose = to_px_transform(origin, MQuat::IDENTITY);
		self.sweep_geometry_filtered(
			&g as *const _ as *const PxGeometry,
			pose,
			direction,
			max_distance,
			mask,
			ignore_body,
		)
	}

	fn sweep_capsule_filtered(
		&self,
		origin: MVec3<f32>,
		radius: f32,
		height: f32,
		rotation: MQuat<f32>,
		direction: MVec3<f32>,
		max_distance: f32,
		mask: u32,
		ignore_body: Option<BodyHandle>,
	) -> Option<SweepHit> {
		let g = unsafe { PxCapsuleGeometry_new(radius.max(0.005), (height * 0.5).max(0.005)) };
		let pose = to_px_transform(origin, (rotation * capsule_y_to_x_quat()).normalize());
		self.sweep_geometry_filtered(
			&g as *const _ as *const PxGeometry,
			pose,
			direction,
			max_distance,
			mask,
			ignore_body,
		)
	}

	fn overlap_sphere(&self, center: MVec3<f32>, radius: f32, mask: u32) -> Vec<BodyHandle> {
		if !radius.is_finite() || radius <= 0.0 || mask == 0 {
			return Vec::new();
		}
		let g = unsafe { PxSphereGeometry_new(radius.max(0.005)) };
		let pose = to_px_transform(center, MQuat::IDENTITY);
		let mut ctx = QueryFilterCtx {
			mask,
			ignore_actor: null(),
			allow_triggers: true,
			touch_all: true,
		};
		let mut out: Vec<BodyHandle> = Vec::new();
		let mut touch_buf: Vec<PxOverlapHit> = unsafe { vec![std::mem::zeroed(); 64] };

		unsafe {
			let _simd = PxSimdGuard::enter();
			let filter_cb = create_raycast_filter_callback_func(query_pre_filter, (&mut ctx as *mut QueryFilterCtx) as *mut c_void);
			let ov_cb = create_overlap_callback(
				collect_overlap_touches,
				noop_finalize,
				touch_buf.as_mut_ptr(),
				touch_buf.len() as u32,
				(&mut out as *mut Vec<BodyHandle>) as *mut c_void,
			);
			let qfd = PxQueryFilterData_new_2(PxQueryFlags::from_bits_truncate(
				(PxQueryFlag::Static as u16) | (PxQueryFlag::Dynamic as u16) | (PxQueryFlag::Prefilter as u16),
			));

			PxSceneQuerySystemBase_overlap(
				self.scene as *const PxSceneQuerySystemBase,
				&g as *const _ as *const PxGeometry,
				&pose,
				ov_cb,
				&qfd,
				filter_cb,
				null(),
				PxGeometryQueryFlags::empty(),
			);

			delete_overlap_callback(ov_cb);
			PxQueryFilterCallback_delete(filter_cb);
		}
		out
	}

	fn contact_manifolds(&self) -> Vec<ContactManifold> {
		self.manifolds.clone()
	}

	fn contacts_for_body(&self, body: BodyHandle) -> Vec<ContactManifold> {
		self
			.manifolds
			.iter()
			.filter(|m| m.body_a == body || m.body_b == body)
			.cloned()
			.collect()
	}

	fn events(&self) -> Vec<PhysicsEvent> {
		if let Ok(evs) = self.event_sink.events.lock() {
			evs.clone()
		} else {
			Vec::new()
		}
	}

	fn clear_contacts(&mut self) {
		self.manifolds.clear();
		if let Ok(mut evs) = self.event_sink.events.lock() {
			evs.clear();
		}
	}
}
