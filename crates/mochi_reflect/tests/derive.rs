// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_math::Vec3;
use mochi_reflect::{Reflect, ReflectError, TypeInfo, Value, get_path, set_path};


#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq)]
enum Mode {
	#[default]
	Fast,
	/// Slower but exact.
	Exact,
}

#[derive(Reflect, Clone, Debug, Default, PartialEq)]
struct Material {
	#[reflect(range(0.0, 1.0))]
	friction: f32,
	restitution: f32,
}

#[derive(Reflect, Clone, Debug, Default, PartialEq)]
struct Body {
	/// Mass in kilograms.
	#[reflect(range(0.0, 1000.0), step = 0.5)]
	mass: f32,
	mode: Mode,
	#[reflect(color, label = "Debug Tint")]
	tint: [f32; 3],
	offset: Vec3<f32>,
	material: Material,
	layers: Vec<u8>,
	target: Option<String>,
	#[reflect(skip)]
	handle: u64,
}

#[derive(Reflect, Clone, Debug, Default, PartialEq)]
struct Label(String);


fn sample() -> Body {
	Body {
		mass: 2.5,
		mode: Mode::Exact,
		tint: [1.0, 0.5, 0.0],
		offset: Vec3::new(0.0, 1.0, 0.0),
		material: Material {
			friction: 0.4,
			restitution: 0.1,
		},
		layers: vec![1, 3],
		target: Some("door".into()),
		handle: 7,
	}
}

#[test]
fn round_trips_through_value_and_drops_skipped_fields() {
	let body = sample();
	let back = Body::from_value(&body.to_value()).unwrap();
	assert_eq!(back, Body { handle: 0, ..body.clone() });
	assert!(body.to_value().field("handle").is_none());
}

#[test]
fn partial_struct_only_changes_listed_fields() {
	let mut body = sample();
	set_path(&mut body, "material.friction", Value::Float(0.9)).unwrap();
	assert_eq!(body.material.friction, 0.9);
	assert_eq!(body.material.restitution, 0.1);
	assert_eq!(body.mass, 2.5);
	assert_eq!(body.handle, 7);
	assert_eq!(get_path(&body, "material.friction"), Some(Value::Float(0.9f32 as f64)));
	assert_eq!(get_path(&body, "layers.1"), Some(Value::Int(3)));
}

#[test]
fn reports_where_a_value_does_not_fit() {
	let mut body = sample();
	let err = set_path(&mut body, "material.friction", Value::Bool(true)).unwrap_err();
	assert_eq!(err.to_string(), "material.friction: expected float, found bool");

	let err = Body::from_value(&Value::Struct(vec![("mode".into(), Value::Enum("Slow".into()))])).unwrap_err();
	assert!(matches!(err, ReflectError::InField { .. }));

	assert!(matches!(u8::from_value(&Value::Int(300)), Err(ReflectError::OutOfRange { .. })));
}

#[test]
fn unknown_fields_are_ignored() {
	let value = Value::Struct(vec![("removed_field".into(), Value::Int(1)), ("mass".into(), Value::Int(3))]);
	assert_eq!(Body::from_value(&value).unwrap().mass, 3.0);
}

#[test]
fn type_info_carries_editor_hints() {
	let TypeInfo::Struct(info) = Body::type_info() else { panic!() };
	assert_eq!(info.name, "Body");
	assert!(info.field("handle").is_none());

	let mass = info.field("mass").unwrap();
	assert_eq!(mass.attrs.range, Some((0.0, 1000.0)));
	assert_eq!(mass.attrs.step, Some(0.5));
	assert_eq!(mass.attrs.doc, Some("Mass in kilograms."));
	assert_eq!(mass.label(), "Mass");

	let tint = info.field("tint").unwrap();
	assert!(tint.attrs.color);
	assert_eq!(tint.label(), "Debug Tint");

	let TypeInfo::Enum(mode) = &info.field("mode").unwrap().ty else {
		panic!()
	};
	assert_eq!(mode.variants[1].doc, Some("Slower but exact."));
	assert_eq!(info.field("target").unwrap().ty, TypeInfo::Option(Box::new(TypeInfo::String)));
}

#[test]
fn newtypes_are_transparent() {
	assert_eq!(Label::type_info(), TypeInfo::String);
	assert_eq!(Label("a".into()).to_value(), Value::String("a".into()));
	assert_eq!(Label::from_value(&Value::String("b".into())).unwrap(), Label("b".into()));
}

#[test]
fn patched_values_apply_like_reflect() {
	let base = Value::Struct(vec![
		("mass".into(), Value::Float(4.0)),
		("material".into(), Value::Struct(vec![("friction".into(), Value::Float(0.2))])),
		("layers".into(), Value::List(vec![Value::Int(1), Value::Int(2)])),
	]);
	let patch = Value::Struct(vec![
		("material".into(), Value::Struct(vec![("restitution".into(), Value::Float(0.5))])),
		("layers".into(), Value::List(vec![Value::Int(7)])),
		("target".into(), Value::String("gate".into())),
	]);
	let mut applied = Body::default();
	applied.apply(&base).unwrap();
	applied.apply(&patch).unwrap();
	assert_eq!(Body::from_value(&base.patched(&patch)).unwrap(), applied);
	assert_eq!(applied.layers, vec![7]);
	assert_eq!((applied.material.friction, applied.material.restitution), (0.2, 0.5));
}
