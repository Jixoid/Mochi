// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use mochi_math::Vec3;
use mochi_reflect::{Reflect, TypeInfo, Value, binary, text};


#[derive(Reflect, Clone, Debug, Default, PartialEq)]
enum Shape {
	#[default]
	Point,
	Box { half_extents: Vec3<f32> },
	Cylinder { radius: f32, height: f32 },
}

#[derive(Reflect, Clone, Debug, Default, PartialEq)]
struct Marker;

#[derive(Reflect, Clone, Debug, Default, PartialEq)]
struct Thing {
	name: String,
	shape: Shape,
	tags: Vec<String>,
	target: Option<u32>,
	#[reflect(asset = "mprefab")]
	prefab: String,
	weight: f64,
}


fn sample() -> Value {
	Value::Struct(vec![
		("name".into(), Value::String("a \"quoted\"\nline".into())),
		("on".into(), Value::Bool(true)),
		("count".into(), Value::Int(-42)),
		("ratio".into(), Value::Float(0.1f32 as f64)),
		("precise".into(), Value::Float(0.1)),
		("pos".into(), Value::Vec3([1.0, -2.5, 3.0])),
		("rot".into(), Value::Vec4([0.0, 0.0, 0.0, 1.0])),
		("uv".into(), Value::Vec2([0.5, 0.25])),
		("id".into(), Value::Entity(u64::MAX - 3)),
		("mode".into(), Value::Enum("Aces".into())),
		("shape".into(), Value::Variant("Box".into(), vec![("half_extents".into(), Value::Vec3([1.0, 2.0, 3.0]))])),
		("items".into(), Value::List(vec![Value::Int(1), Value::None, Value::String("x".into())])),
		("empty".into(), Value::Struct(vec![])),
		("nested".into(), Value::Struct(vec![("k".into(), Value::List(vec![]))])),
	])
}

#[test]
fn text_round_trips() {
	let value = sample();
	let src = text::to_text(&value);
	let back = text::from_text(&src).unwrap();
	assert!(src.contains("ratio: 0.1,"), "f32 values print short: {src}");
	// Short f32 text reads back as the nearest f64, which narrows to the same f32.
	assert_eq!(f32::from_value(back.field("ratio").unwrap()), Ok(0.1f32));
	let Value::Struct(mut fields) = back else { panic!() };
	let Value::Struct(mut expected) = value else { panic!() };
	fields.retain(|(n, _)| n != "ratio");
	expected.retain(|(n, _)| n != "ratio");
	assert_eq!(fields, expected, "{src}");
}

#[test]
fn binary_round_trips() {
	let value = sample();
	let bytes = binary::to_bytes(&value);
	let (back, read) = binary::decode(&bytes).unwrap();
	assert_eq!((back, read), (value, bytes.len()));
	assert!(binary::decode(&bytes[..bytes.len() - 1]).is_err());
}

#[test]
fn text_accepts_hand_written_ron() {
	let src = r#"
		// comment
		{
			"Name": "Cube",
			"Transform": (translation: (0, 1, 0), scale: Some((2.0, 2.0, 2.0)),),
			"Marker": (),
			/* block */ "Shape": Cylinder(radius: 1e-1, height: 2),
		}
	"#;
	let value = text::from_text(src).unwrap();
	assert_eq!(value.get_path("Transform.translation"), Some(&Value::Vec3([0.0, 1.0, 0.0])));
	assert_eq!(value.get_path("Transform.scale"), Some(&Value::Vec3([2.0, 2.0, 2.0])));
	assert_eq!(Marker::from_value(value.field("Marker").unwrap()), Ok(Marker));
	assert_eq!(
		Shape::from_value(value.field("Shape").unwrap()),
		Ok(Shape::Cylinder { radius: 0.1, height: 2.0 })
	);

	let err = text::from_text("(a: 1,\n b: ?)").unwrap_err();
	assert_eq!((err.line, err.column), (2, 5));
}

#[test]
fn data_enums_reflect() {
	let mut thing = Thing {
		shape: Shape::Box {
			half_extents: Vec3::new(1.0, 1.0, 1.0),
		},
		..Default::default()
	};
	let round = Thing::from_value(&thing.to_value()).unwrap();
	assert_eq!(round, thing);

	// A partial value of the same variant changes only the named field.
	thing
		.apply(&Value::Struct(vec![(
			"shape".into(),
			Value::Variant("Box".into(), vec![]),
		)]))
		.unwrap();
	assert_eq!(thing.shape, Shape::Box { half_extents: Vec3::new(1.0, 1.0, 1.0) });

	// Switching variant starts from defaults; a bare name selects a variant with fields too.
	thing.apply(&Value::Struct(vec![("shape".into(), Value::Enum("Cylinder".into()))])).unwrap();
	assert_eq!(thing.shape, Shape::Cylinder { radius: 0.0, height: 0.0 });

	let TypeInfo::Struct(info) = Thing::type_info() else { panic!() };
	assert_eq!(info.field("prefab").unwrap().attrs.asset, Some("mprefab"));
	let TypeInfo::Enum(shape) = &info.field("shape").unwrap().ty else { panic!() };
	assert_eq!(shape.variants[2].fields.len(), 2);
}
