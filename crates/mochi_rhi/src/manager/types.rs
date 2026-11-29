/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/

use bitflags::bitflags;


bitflags! {
	#[derive(Copy, Clone, Debug, PartialEq, Eq)]
	pub struct AllocationCreate: u32 {
		const Dedicated           = 1 << 0;
		const Mapped              = 1 << 1;
		const HostSequentialWrite = 1 << 2;
		const HostRandomAccess    = 1 << 3;
		const HostTransfer        = 1 << 4;
	}
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AllocationLocation {
	Auto,
	PreferDevice,
	PreferHost,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TransferTime {
	Now,
	Lazy,
}
