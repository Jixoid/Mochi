// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın

use mochi_rhi::ShaderFormat;

#[derive(Copy, Clone)]
pub struct BuiltinShader {
	pub spirv: &'static [u8],
	pub dxil: &'static [u8],
}

impl BuiltinShader {
	pub const fn for_format(&self, format: ShaderFormat) -> &'static [u8] {
		match format {
			ShaderFormat::Spirv => self.spirv,
			ShaderFormat::Dxil => self.dxil,
		}
	}
}

macro_rules! builtin_shader {
	($name:literal) => {
		BuiltinShader {
			spirv: include_bytes!(concat!("../../../res/shaders/", $name, ".spv")),
			dxil: include_bytes!(concat!("../../../res/shaders/", $name, ".dxil")),
		}
	};
}

pub const FULLSCREEN_VERT: BuiltinShader = builtin_shader!("fullscreen.vert");
pub const FULLSCREEN_BLIT_FRAG: BuiltinShader = builtin_shader!("fullscreen_blit.frag");

pub const HUD_VERT: BuiltinShader = builtin_shader!("hud.vert");
pub const HUD_FRAG: BuiltinShader = builtin_shader!("hud.frag");

pub const DEBUG_LINE_VERT: BuiltinShader = builtin_shader!("debug_line.vert");
pub const DEBUG_LINE_FRAG: BuiltinShader = builtin_shader!("debug_line.frag");
pub const DEBUG_BILLBOARD_VERT: BuiltinShader = builtin_shader!("debug_billboard.vert");
pub const DEBUG_BILLBOARD_FRAG: BuiltinShader = builtin_shader!("debug_billboard.frag");
pub const DEBUG_GRID_VERT: BuiltinShader = builtin_shader!("debug_grid.vert");
pub const DEBUG_GRID_FRAG: BuiltinShader = builtin_shader!("debug_grid.frag");

pub const DEPTH_DOWNSAMPLE_FRAG: BuiltinShader = builtin_shader!("depth_downsample.frag");
pub const VELOCITY_FRAG: BuiltinShader = builtin_shader!("velocity.frag");

pub const SKYBOX_VERT: BuiltinShader = builtin_shader!("skybox.vert");
pub const SKYBOX_FRAG: BuiltinShader = builtin_shader!("skybox.frag");
pub const SKY_PROCEDURAL_FRAG: BuiltinShader = builtin_shader!("sky_procedural.frag");
pub const EQUIRECT_TO_CUBE_FRAG: BuiltinShader = builtin_shader!("equirect_to_cube.frag");
pub const BRDF_LUT_FRAG: BuiltinShader = builtin_shader!("brdf_lut.frag");
pub const IBL_IRRADIANCE_FRAG: BuiltinShader = builtin_shader!("ibl_irradiance.frag");
pub const IBL_PREFILTER_FRAG: BuiltinShader = builtin_shader!("ibl_prefilter.frag");

pub const PARTICLE_VERT: BuiltinShader = builtin_shader!("particle.vert");
pub const PARTICLE_FRAG: BuiltinShader = builtin_shader!("particle.frag");

pub const LUMINANCE_HISTOGRAM_COMP: BuiltinShader = builtin_shader!("luminance_histogram.comp");
pub const LUMINANCE_AVG_COMP: BuiltinShader = builtin_shader!("luminance_avg.comp");
pub const CLUSTER_BUILD_COMP: BuiltinShader = builtin_shader!("cluster_build.comp");
pub const CLUSTER_CULL_COMP: BuiltinShader = builtin_shader!("cluster_cull.comp");

pub const SHADOW_VERT: BuiltinShader = builtin_shader!("shadow.vert");
pub const PBR_VERT: BuiltinShader = builtin_shader!("pbr.vert");
pub const PBR_FRAG: BuiltinShader = builtin_shader!("pbr.frag");

pub const SSAO_FRAG: BuiltinShader = builtin_shader!("ssao.frag");
pub const SSAO_BLUR_FRAG: BuiltinShader = builtin_shader!("ssao_blur.frag");
pub const BLOOM_DOWNSAMPLE_FRAG: BuiltinShader = builtin_shader!("bloom_downsample.frag");
pub const BLOOM_UPSAMPLE_FRAG: BuiltinShader = builtin_shader!("bloom_upsample.frag");
pub const DOF_FRAG: BuiltinShader = builtin_shader!("dof.frag");
pub const MOTION_BLUR_FRAG: BuiltinShader = builtin_shader!("motion_blur.frag");
pub const TONEMAP_FRAG: BuiltinShader = builtin_shader!("tonemap.frag");

pub const FXAA_FRAG: BuiltinShader = builtin_shader!("fxaa.frag");
pub const TAA_FRAG: BuiltinShader = builtin_shader!("taa.frag");
pub const TAA_SHARPEN_FRAG: BuiltinShader = builtin_shader!("taa_sharpen.frag");
pub const FSR3_UPSCALE_FRAG: BuiltinShader = builtin_shader!("fsr3_upscale.frag");
pub const FSR3_FRAME_GEN_FRAG: BuiltinShader = builtin_shader!("fsr3_frame_gen.frag");

pub const SMAA_EDGE_VERT: BuiltinShader = builtin_shader!("smaa_edge.vert");
pub const SMAA_EDGE_FRAG: BuiltinShader = builtin_shader!("smaa_edge.frag");
pub const SMAA_BLEND_VERT: BuiltinShader = builtin_shader!("smaa_blend.vert");
pub const SMAA_BLEND_FRAG: BuiltinShader = builtin_shader!("smaa_blend.frag");
pub const SMAA_NEIGHBOR_VERT: BuiltinShader = builtin_shader!("smaa_neighbor.vert");
pub const SMAA_NEIGHBOR_FRAG: BuiltinShader = builtin_shader!("smaa_neighbor.frag");
pub const SMAA_NEIGHBOR_REPROJECT_FRAG: BuiltinShader = builtin_shader!("smaa_neighbor_reproject.frag");
pub const SMAA_RESOLVE_VERT: BuiltinShader = builtin_shader!("smaa_resolve.vert");
pub const SMAA_RESOLVE_FRAG: BuiltinShader = builtin_shader!("smaa_resolve.frag");
