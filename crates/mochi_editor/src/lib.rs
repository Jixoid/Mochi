// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! Scene editing without a UI, shared by Mochi Studio and `mochi-server`: the scene document with prefab instances
//! expanded, edits as invertible ops ([`Tx`]), per-user undo, component locks, and [`SceneSession`], the copy of a
//! scene that several people and agents edit.


mod actor;
mod doc;
mod history;
mod locks;
mod ops;
mod refs;
mod registry;
pub mod scene_doc;
mod session;
mod tx;
mod view;


pub use actor::{Actor, ActorKind, SessionId, UserId};
pub use doc::{DocChange, SceneDoc};
pub use locks::{LEASE, Lock, LockKey, conflict};
pub use ops::{Op, Slot, locate};
pub use refs::{Found, find, node_ref, visit};
pub use registry::{holds_scene_settings, is_scene_setting, registry};
pub use session::{Committed, Presence, SceneSession};
pub use tx::{Tx, TxOutput};
pub use view::{Node, NodeSource, PrefabCache, ensure_ids, entity_at, entity_at_mut};
