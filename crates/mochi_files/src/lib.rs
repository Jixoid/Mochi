/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


pub mod masset;
#[cfg(feature = "raw")]
pub mod masset_raw;
pub mod mpak;
pub mod mscene;
#[cfg(feature = "raw")]
pub mod mscene_raw;


const MAGIC: [u8; 10] = *b"\x1b<<QAOS!>>";

const MASSET_MAGIC: [u8; 22] = *b"mochi-engine-assetpack";
const MSCENE_MAGIC: [u8; 22] = *b"mochi-engine-scenepack";
const MRTPAK_MAGIC: [u8; 22] = *b"mochi-engine-rtpackage";
