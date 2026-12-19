// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! How MCP clients name entities, stable across edits that move them: a document entity by its id (`"1234"`), or
//! `"path:0.2"` (document path) when it has none; a prefab's entity inside an instance as `"<instance>/<id in prefab>"`.
//! Entities of prefabs nested in other prefabs have no reference: they are edited in their own prefab.


use mochi_files::document::Document;

use crate::doc::SceneDoc;
use crate::view::{Node, NodeSource, entity_at};


/// A node found by its reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
	pub source: NodeSource,
	/// The scene entity it belongs to and its hierarchy positions below it, as the selection stores them.
	pub root: usize,
	pub positions: Vec<usize>,
}


fn own_ref(scene: &Document, path: &[usize]) -> Option<String> {
	let entity = entity_at(scene, path)?;
	Some(match entity.id {
		Some(id) => id.to_string(),
		None => format!("path:{}", path.iter().map(usize::to_string).collect::<Vec<_>>().join(".")),
	})
}

pub fn node_ref(scene: &Document, source: &NodeSource) -> Option<String> {
	match source {
		NodeSource::Own(path) => own_ref(scene, path),
		NodeSource::Inner { instance, target } => Some(format!("{}/{target}", own_ref(scene, instance)?)),
		NodeSource::ReadOnly => None,
	}
}


/// Calls `f` on every node depth-first with its scene entity index and hierarchy positions.
pub fn visit(nodes: &[Node], f: &mut impl FnMut(&Node, usize, &[usize])) {
	fn walk(node: &Node, root: usize, positions: &mut Vec<usize>, f: &mut impl FnMut(&Node, usize, &[usize])) {
		f(node, root, positions);
		for (i, child) in node.children.iter().enumerate() {
			positions.push(i);
			walk(child, root, positions, f);
			positions.pop();
		}
	}
	for (root, node) in nodes.iter().enumerate() {
		walk(node, root, &mut Vec::new(), f);
	}
}


pub fn find(doc: &mut SceneDoc, reference: &str) -> Result<Found, String> {
	let reference = reference.trim();
	let nodes = doc.view();
	let mut found = None;
	visit(&nodes, &mut |node, root, positions| {
		if found.is_none() && node_ref(doc, &node.source).as_deref() == Some(reference) {
			found = Some(Found {
				source: node.source.clone(),
				root,
				positions: positions.to_vec(),
			});
		}
	});
	found.ok_or_else(|| format!("No entity `{reference}` in the open scene; list_entities gives the references"))
}


#[cfg(test)]
mod tests {
	use super::*;
	use crate::scene_doc::new_entity;
	use mochi_math::Vec3;

	#[test]
	fn finds_children_by_id() {
		let mut root = new_entity("Root", Vec3::ZERO, Vec::new());
		let kid = new_entity("Kid", Vec3::ZERO, Vec::new());
		let kid_id = kid.id.unwrap();
		root.children.push(kid);
		let root_id = root.id.unwrap();
		let mut doc = SceneDoc::new(std::env::temp_dir(), "t.mscene.ron", Document { entities: vec![root] });

		let found = find(&mut doc, &root_id.to_string()).unwrap();
		assert_eq!(found.source, NodeSource::Own(vec![0]));

		let found = find(&mut doc, &kid_id.to_string()).unwrap();
		assert_eq!(found.source, NodeSource::Own(vec![0, 0]));
		assert_eq!((found.root, found.positions), (0, vec![0]));

		assert!(find(&mut doc, "42").is_err());
	}
}
