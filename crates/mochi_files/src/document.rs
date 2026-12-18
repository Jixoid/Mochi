// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! Scene and prefab documents. Both are a tree of entities, each a map from component name to reflected value; the
//! format knows nothing about particular components (the component registry gives values their meaning).
//!
//! Text (`.mscene.ron`, `.mprefab.ron`):
//!
//! ```ron
//! (
//!     entities: [
//!         (
//!             id: Entity(4711),               // optional stable id, for references between entities
//!             prefab: "prefabs/crate.mprefab.ron", // optional: this entity is an instance of that prefab
//!             components: {
//!                 "Name": "Crate",
//!                 "Transform": (translation: (0.0, 1.0, 0.0)),
//!             },
//!             // Instances only: changes to the prefab's entities, by their id in the prefab.
//!             overrides: [
//!                 (target: Entity(3), components: {"PointLight": (intensity: 4.0), "Rotator": None}),
//!             ],
//!             removed: [Entity(5)],
//!             children: [],
//!         ),
//!     ],
//! )
//! ```
//!
//! Cooked files (`.mscene`, `.mprefab`) hold the same tree in the binary value encoding of `mochi_reflect`.


use std::fmt;

use mochi_reflect::{Value, binary, text};

use crate::{MAGIC, MPREFAB_MAGIC, MSCENE_MAGIC};


const FORMAT_VERSION: u16 = 4;
const HEADER_LEN: usize = MAGIC.len() + MSCENE_MAGIC.len() + 2;


#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DocumentKind {
	Scene,
	Prefab,
}

impl DocumentKind {
	fn magic(self) -> &'static [u8; 22] {
		match self {
			Self::Scene => &MSCENE_MAGIC,
			Self::Prefab => &MPREFAB_MAGIC,
		}
	}

	/// The kind of a source or cooked file, from its extension.
	pub fn of_path(path: &str) -> Option<Self> {
		let path = path.strip_suffix(".ron").unwrap_or(path);
		if path.ends_with(".mscene") {
			Some(Self::Scene)
		} else if path.ends_with(".mprefab") {
			Some(Self::Prefab)
		} else {
			None
		}
	}
}


#[derive(Debug)]
pub enum DocumentError {
	Text(text::TextError),
	Binary(binary::DecodeError),
	/// Cooked by another engine version or not a document of the expected kind.
	Header,
	/// Valid syntax, but not the shape of a document.
	Shape(String),
}

impl fmt::Display for DocumentError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::Text(e) => write!(f, "{e}"),
			Self::Binary(e) => write!(f, "{e}"),
			Self::Header => write!(f, "not a current cooked document (recompile the project)"),
			Self::Shape(e) => write!(f, "{e}"),
		}
	}
}

impl std::error::Error for DocumentError {}

impl From<text::TextError> for DocumentError {
	fn from(e: text::TextError) -> Self {
		Self::Text(e)
	}
}


/// Changes an instance makes to one entity of its prefab.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Override {
	/// The entity's id in the prefab.
	pub target: u64,
	/// Patched onto the entity's components; `None` removes a component.
	pub components: Vec<(String, Value)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EntityDocument {
	pub id: Option<u64>,
	/// Source path of the prefab this entity instantiates. Its components are patched onto the prefab root's (`None`
	/// removes one), and its children are added to the prefab's. See [`crate::prefab`].
	pub prefab: Option<String>,
	/// Component name and value, in file order.
	pub components: Vec<(String, Value)>,
	/// Instances only: changes to the prefab's other entities.
	pub overrides: Vec<Override>,
	/// Instances only: ids of prefab entities (with their children) left out of this instance.
	pub removed: Vec<u64>,
	pub children: Vec<EntityDocument>,
}

impl EntityDocument {
	pub fn component(&self, name: &str) -> Option<&Value> {
		self.components.iter().find(|(n, _)| n == name).map(|(_, v)| v)
	}

	pub fn component_mut(&mut self, name: &str) -> Option<&mut Value> {
		self.components.iter_mut().find(|(n, _)| n == name).map(|(_, v)| v)
	}

	pub fn has(&self, name: &str) -> bool {
		self.component(name).is_some()
	}

	/// Replaces the component's value, or adds it at the end.
	pub fn set_component(&mut self, name: &str, value: Value) {
		match self.component_mut(name) {
			Some(v) => *v = value,
			None => self.components.push((name.to_string(), value)),
		}
	}

	pub fn remove_component(&mut self, name: &str) -> Option<Value> {
		let index = self.components.iter().position(|(n, _)| n == name)?;
		Some(self.components.remove(index).1)
	}

	/// The override for the prefab entity `target`, created when missing.
	pub fn override_mut(&mut self, target: u64) -> &mut Override {
		let index = match self.overrides.iter().position(|o| o.target == target) {
			Some(i) => i,
			None => {
				self.overrides.push(Override {
					target,
					components: Vec::new(),
				});
				self.overrides.len() - 1
			}
		};
		&mut self.overrides[index]
	}

	/// The `Name` component's text, if any.
	pub fn name(&self) -> Option<&str> {
		match self.component("Name") {
			Some(Value::String(s)) => Some(s),
			_ => None,
		}
	}

	fn to_value(&self) -> Value {
		let mut fields = Vec::new();
		if let Some(id) = self.id {
			fields.push(("id".to_string(), Value::Entity(id)));
		}
		if let Some(prefab) = &self.prefab {
			fields.push(("prefab".to_string(), Value::String(prefab.clone())));
		}
		fields.push(("components".to_string(), Value::Struct(self.components.clone())));
		if !self.overrides.is_empty() {
			let overrides = self
				.overrides
				.iter()
				.map(|o| {
					Value::Struct(vec![
						("target".to_string(), Value::Entity(o.target)),
						("components".to_string(), Value::Struct(o.components.clone())),
					])
				})
				.collect();
			fields.push(("overrides".to_string(), Value::List(overrides)));
		}
		if !self.removed.is_empty() {
			fields.push(("removed".to_string(), Value::List(self.removed.iter().map(|id| Value::Entity(*id)).collect())));
		}
		fields.push(("children".to_string(), Value::List(self.children.iter().map(Self::to_value).collect())));
		Value::Struct(fields)
	}

	fn from_value(value: &Value, path: &str) -> Result<Self, DocumentError> {
		let shape = |what: &str| DocumentError::Shape(format!("{path}: {what}"));
		let Value::Struct(fields) = value else {
			return Err(shape("an entity must be `(components: {...}, ...)`"));
		};
		let mut entity = Self::default();
		for (name, v) in fields {
			match (name.as_str(), v) {
				("id", Value::Entity(id)) => entity.id = Some(*id),
				("id", Value::None) | ("prefab", Value::None) => {}
				("id", _) => return Err(shape("`id` must be `Entity(<number>)`")),
				("prefab", Value::String(p)) => entity.prefab = Some(p.clone()),
				("prefab", _) => return Err(shape("`prefab` must be a path string")),
				("components", Value::Struct(c)) => entity.components = c.clone(),
				("components", _) => return Err(shape("`components` must be a map `{ \"Name\": value }`")),
				("overrides", Value::List(items)) => {
					for item in items {
						let (Some(Value::Entity(target)), Some(Value::Struct(components))) = (item.field("target"), item.field("components"))
						else {
							return Err(shape("an override must be `(target: Entity(<id>), components: {...})`"));
						};
						entity.overrides.push(Override {
							target: *target,
							components: components.clone(),
						});
					}
				}
				("overrides", _) => return Err(shape("`overrides` must be a list")),
				("removed", Value::List(items)) => {
					for item in items {
						let Value::Entity(id) = item else {
							return Err(shape("`removed` must list `Entity(<id>)`s"));
						};
						entity.removed.push(*id);
					}
				}
				("removed", _) => return Err(shape("`removed` must be a list")),
				("children", Value::List(items)) => {
					entity.children = items
						.iter()
						.enumerate()
						.map(|(i, c)| Self::from_value(c, &format!("{path}.children[{i}]")))
						.collect::<Result<_, _>>()?;
				}
				("children", _) => return Err(shape("`children` must be a list")),
				(other, _) => return Err(shape(&format!("unknown entity field `{other}`"))),
			}
		}
		Ok(entity)
	}

	fn write_text(&self, out: &mut String, indent: usize) {
		let pad = |out: &mut String, n: usize| out.push_str(&"    ".repeat(n));
		out.push_str("(\n");
		if let Some(id) = self.id {
			pad(out, indent + 1);
			out.push_str(&format!("id: Entity({id}),\n"));
		}
		if let Some(prefab) = &self.prefab {
			pad(out, indent + 1);
			out.push_str("prefab: ");
			out.push_str(&text::to_text_at(&Value::String(prefab.clone()), indent + 1));
			out.push_str(",\n");
		}
		pad(out, indent + 1);
		out.push_str("components: ");
		out.push_str(&text::map_to_text(&self.components, indent + 1));
		out.push_str(",\n");
		if !self.overrides.is_empty() {
			pad(out, indent + 1);
			out.push_str("overrides: [\n");
			for o in &self.overrides {
				pad(out, indent + 2);
				out.push_str(&format!("(target: Entity({}), components: ", o.target));
				out.push_str(&text::map_to_text(&o.components, indent + 2));
				out.push_str("),\n");
			}
			pad(out, indent + 1);
			out.push_str("],\n");
		}
		if !self.removed.is_empty() {
			pad(out, indent + 1);
			let ids: Vec<String> = self.removed.iter().map(|id| format!("Entity({id})")).collect();
			out.push_str(&format!("removed: [{}],\n", ids.join(", ")));
		}
		if !self.children.is_empty() {
			pad(out, indent + 1);
			out.push_str("children: [\n");
			for child in &self.children {
				pad(out, indent + 2);
				child.write_text(out, indent + 2);
				out.push_str(",\n");
			}
			pad(out, indent + 1);
			out.push_str("],\n");
		}
		pad(out, indent);
		out.push(')');
	}

	fn visit<'a>(&'a self, parent: Option<usize>, out: &mut Vec<(Option<usize>, &'a EntityDocument)>) {
		let index = out.len();
		out.push((parent, self));
		for child in &self.children {
			child.visit(Some(index), out);
		}
	}
}


/// A scene or prefab: the root entities, each with its children.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Document {
	pub entities: Vec<EntityDocument>,
}

impl Document {
	pub fn from_text(src: &str) -> Result<Self, DocumentError> {
		Self::from_value(&text::from_text(src)?)
	}

	pub fn to_text(&self) -> String {
		let mut out = String::from("(\n    entities: [\n");
		for entity in &self.entities {
			out.push_str("        ");
			entity.write_text(&mut out, 2);
			out.push_str(",\n");
		}
		out.push_str("    ],\n)\n");
		out
	}

	/// Reads a cooked document of the given kind.
	pub fn from_bytes(kind: DocumentKind, bytes: &[u8]) -> Result<Self, DocumentError> {
		if !is_current_format(kind, bytes) {
			return Err(DocumentError::Header);
		}
		let (value, _) = binary::decode(&bytes[HEADER_LEN..]).map_err(DocumentError::Binary)?;
		Self::from_value(&value)
	}

	pub fn to_bytes(&self, kind: DocumentKind) -> Vec<u8> {
		let mut out = Vec::with_capacity(HEADER_LEN + 256);
		out.extend_from_slice(&MAGIC);
		out.extend_from_slice(kind.magic());
		out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
		binary::encode(&self.to_value(), &mut out);
		out
	}

	/// Every entity depth-first (parents before children), with the index of its parent in the same list.
	pub fn flatten(&self) -> Vec<(Option<usize>, &EntityDocument)> {
		let mut out = Vec::new();
		for entity in &self.entities {
			entity.visit(None, &mut out);
		}
		out
	}

	fn to_value(&self) -> Value {
		Value::Struct(vec![(
			"entities".to_string(),
			Value::List(self.entities.iter().map(EntityDocument::to_value).collect()),
		)])
	}

	fn from_value(value: &Value) -> Result<Self, DocumentError> {
		let Value::Struct(fields) = value else {
			return Err(DocumentError::Shape("a document must be `(entities: [...])`".into()));
		};
		let mut doc = Self::default();
		for (name, v) in fields {
			match (name.as_str(), v) {
				("entities", Value::List(items)) => {
					doc.entities = items
						.iter()
						.enumerate()
						.map(|(i, e)| EntityDocument::from_value(e, &format!("entities[{i}]")))
						.collect::<Result<_, _>>()?;
				}
				("entities", _) => return Err(DocumentError::Shape("`entities` must be a list".into())),
				(other, _) => return Err(DocumentError::Shape(format!("unknown document field `{other}`"))),
			}
		}
		Ok(doc)
	}
}

/// Whether `header` starts a cooked document of `kind` in the current format.
pub fn is_current_format(kind: DocumentKind, header: &[u8]) -> bool {
	header.len() >= HEADER_LEN
		&& header[..MAGIC.len()] == MAGIC
		&& header[MAGIC.len()..MAGIC.len() + 22] == *kind.magic()
		&& u16::from_le_bytes([header[HEADER_LEN - 2], header[HEADER_LEN - 1]]) == FORMAT_VERSION
}
