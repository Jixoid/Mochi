// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


// Shared layout of the auto-exposure state buffer (mirrors `mochi_rendering::auto_exposure`).
// Requires: GL_EXT_buffer_reference, GL_EXT_buffer_reference_uvec2, GL_EXT_scalar_block_layout.

#ifndef MOCHI_AUTO_EXPOSURE_GLSL
#define MOCHI_AUTO_EXPOSURE_GLSL

#define AE_HISTOGRAM_BINS 256u
// Fixed log2-luminance range covered by the histogram; bin 0 collects (near) black pixels.
#define AE_MIN_LOG_LUM -10.0
#define AE_LOG_LUM_RANGE 22.0

layout(buffer_reference, scalar) buffer ExposureState {
	uint histogram[AE_HISTOGRAM_BINS];
	float adapted_log_lum; // adapted scene luminance (log2)
	float exposure;        // linear exposure multiplier applied by the tonemapper
	uint initialized;      // 0 = snap to the next measurement
	uint _pad;
};

#endif
