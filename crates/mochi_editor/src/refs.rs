// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! How MCP clients name entities, stable across edits that move them: a document entity by its id (`"1234"`), or
//! `"path:0.2"` (document path) when it has none; a prefab's entity inside an instance as `"<instance>/<id in prefab>"`.
//! Entities of prefabs nested in other prefabs have no reference: they are edited in their own prefab. A name (`Lamp`) or
//! a path of names (`Corridor/Lamp`) works too when only one entity fits.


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
	match found {
		Some(found) => Ok(found),
		None => find_named(doc, &nodes, reference),
	}
}

/// The only entity whose name, after those of its ancestors, ends with the `/`-separated names in `reference`.
fn find_named(doc: &SceneDoc, nodes: &[Node], reference: &str) -> Result<Found, String> {
	let wanted: Vec<&str> = reference.split('/').collect();
	let mut found = Vec::new();
	visit(nodes, &mut |node, root, positions| {
		let mut names = vec![nodes[root].entity.name()];
		let mut at = &nodes[root];
		for &i in positions {
			at = &at.children[i];
			names.push(at.entity.name());
		}
		let fits = names.len() >= wanted.len() && names[names.len() - wanted.len()..].iter().zip(&wanted).all(|(n, w)| *n == Some(*w));
		if fits {
			found.push(Found {
				source: node.source.clone(),
				root,
				positions: positions.to_vec(),
			});
		}
	});
	match found.len() {
		0 => Err(format!(
			"No entity `{reference}` in the open scene; list_entities gives the references"
		)),
		1 => Ok(found.remove(0)),
		_ => {
			let refs: Vec<String> = found.iter().filter_map(|f| node_ref(doc, &f.source)).collect();
			Err(format!(
				"{} entities are named `{reference}`; use one of the references {}",
				found.len(),
				refs.join(", ")
			))
		}
	}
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

		assert_eq!(find(&mut doc, "Kid").unwrap().source, NodeSource::Own(vec![0, 0]));
		assert_eq!(find(&mut doc, "Root/Kid").unwrap().source, NodeSource::Own(vec![0, 0]));
		assert!(find(&mut doc, "Kid/Root").is_err());

		let mut entities = doc.entities.clone();
		entities.push(new_entity("Kid", Vec3::ZERO, Vec::new()));
		let mut doc = SceneDoc::new(std::env::temp_dir(), "t.mscene.ron", Document { entities });
		assert!(find(&mut doc, "Kid").unwrap_err().contains(&kid_id.to_string()));
		assert!(find(&mut doc, "Root/Kid").is_ok());
	}
}
