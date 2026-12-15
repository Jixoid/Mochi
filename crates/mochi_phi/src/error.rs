// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use crate::body::BodyHandle;
use crate::collider::ColliderHandle;
use crate::joint::JointHandle;


#[derive(Clone, Debug, PartialEq)]
pub enum PhiError {
	BodyNotFound(BodyHandle),
	ColliderNotFound(ColliderHandle),
	JointNotFound(JointHandle),
	BackendInitFailed(String),
	InvalidShape(String),
	SimulationError(String),
	UnsupportedFeature(String),
}

impl std::fmt::Display for PhiError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::BodyNotFound(h) => write!(f, "Rigid body handle {:?} not found in physics world", h),
			Self::ColliderNotFound(h) => write!(f, "Collider handle {:?} not found in physics world", h),
			Self::JointNotFound(h) => write!(f, "Joint handle {:?} not found in physics world", h),
			Self::BackendInitFailed(msg) => write!(f, "Physics backend initialization failed: {msg}"),
			Self::InvalidShape(msg) => write!(f, "Invalid collision shape: {msg}"),
			Self::SimulationError(msg) => write!(f, "Physics simulation step error: {msg}"),
			Self::UnsupportedFeature(msg) => write!(f, "Unsupported physics feature: {msg}"),
		}
	}
}

impl std::error::Error for PhiError {}

pub type PhiResult<T> = Result<T, PhiError>;
