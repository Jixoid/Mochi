// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


pub mod aa;
pub mod auto_exposure;
pub mod cluster;
pub mod debug_draw;
pub mod depth_prepass;
pub mod environment;
pub mod frame;
pub mod frame_gen;
pub mod gpu_profiler;
pub mod fsr;
pub mod hud;
pub mod particles;
pub mod post_process;
pub mod queue;
pub mod shaders;
pub mod shadow;
pub mod smaa;
pub mod ssao;
pub mod system;
pub mod taa;
pub mod velocity;


pub use aa::*;
pub use cluster::*;
pub use debug_draw::*;
pub use environment::*;
pub use frame::*;
pub use frame_gen::*;
pub use gpu_profiler::*;
pub use fsr::*;
pub use hud::*;
pub use particles::*;
pub use post_process::*;
pub use queue::*;
pub use shadow::*;
pub use smaa::*;
pub use ssao::*;
pub use depth_prepass::DepthPrepass;
pub use system::*;
pub use taa::*;
pub use velocity::*;

pub(crate) type HistoryTargetPair = ([Box<dyn mochi_rhi::Image2>; 2], [Box<dyn mochi_rhi::View2>; 2], [u32; 2]);
