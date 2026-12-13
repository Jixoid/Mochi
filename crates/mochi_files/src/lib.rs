// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


pub mod masset;
#[cfg(feature = "raw")]
pub mod masset_raw;
pub mod mpak;
pub mod mprefab;
#[cfg(feature = "raw")]
pub mod mprefab_raw;
pub mod mscene;
#[cfg(feature = "raw")]
pub mod mscene_raw;
pub mod shader_graph;


const MAGIC: [u8; 10] = *b"\x1b<<QAOS!>>";

const MASSET_MAGIC:  [u8; 22] = *b"mochi-engine-assetpack";
const MSCENE_MAGIC:  [u8; 22] = *b"mochi-engine-scenepack";
const MPREFAB_MAGIC: [u8; 22] = *b"mochi-engine-prefabpak";
const MRTPAK_MAGIC:  [u8; 22] = *b"mochi-engine-rtpackage";
