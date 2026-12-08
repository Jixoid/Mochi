// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use mochi_rhi::{
	CompareOp, DepthBias, DepthStateBuilder, Format, Image2, ImageAspect, ImageSubresourceRange, MsaaSamples, View2Builder, View2Type,
};


struct DummyImage;
impl Image2 for DummyImage {
	fn extent(&self) -> (u32, u32) {
		(64, 64)
	}
	fn format(&self) -> Format {
		Format::V4Norm8U
	}
	fn mip_levels(&self) -> u32 {
		1
	}
	fn array_layers(&self) -> u32 {
		1
	}
	fn samples(&self) -> MsaaSamples {
		MsaaSamples::Off
	}
}


#[test]
fn depth_state_builder_defaults_and_overrides() {
	let default_state = DepthStateBuilder::new(Format::Depth32f, true).build();
	assert_eq!(default_state.format, Format::Depth32f);
	assert!(default_state.write_enable);
	assert!(default_state.test_enable);
	assert_eq!(default_state.compare_op, CompareOp::LessOrEqual);
	assert!(!default_state.depth_clamp);
	assert!(default_state.bias.is_none());

	let custom = DepthStateBuilder::new(Format::Depth32f, false)
		.test_enable(false)
		.compare_op(CompareOp::Greater)
		.depth_clamp(true)
		.bias(DepthBias::new(1.25, 1.75, 0.0))
		.build();
	assert!(!custom.write_enable);
	assert!(!custom.test_enable);
	assert_eq!(custom.compare_op, CompareOp::Greater);
	assert!(custom.depth_clamp);
	let bias = custom.bias.expect("bias should be set");
	assert!((bias.constant_factor - 1.25).abs() < 1e-6);
	assert!((bias.slope_factor - 1.75).abs() < 1e-6);
}

#[test]
fn view2_builder_configures_type_range_and_aspect() {
	let img = DummyImage;
	let builder = View2Builder::new(&img, Format::V4Norm8U)
		.view_type(View2Type::D2Array)
		.mip_range(1, Some(4))
		.layer_range(2, Some(6))
		.aspect(ImageAspect::Color);

	assert_eq!(builder.format, Format::V4Norm8U);
	assert_eq!(builder.view_type, Some(View2Type::D2Array));
	assert_eq!(builder.aspect, Some(ImageAspect::Color));
	let range = builder.range.expect("range should be populated");
	assert_eq!(
		range,
		ImageSubresourceRange {
			base_mip_level: 1,
			level_count: Some(4),
			base_array_layer: 2,
			layer_count: Some(6),
		}
	);
}
