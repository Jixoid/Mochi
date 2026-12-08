// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use bitflags::bitflags;


#[derive(Clone, Debug)]
pub struct Queue {
	family: u32,
}

impl Queue {
	pub fn new(family: u32) -> Self {
		Self { family }
	}

	pub fn family(&self) -> u32 {
		self.family
	}
}

#[derive(Clone, Debug, Default)]
pub struct QueueGroup {
	primary: Vec<Queue>,
	secondary: Vec<Queue>,
}

impl QueueGroup {
	pub fn new() -> Self {
		Self {
			primary: Vec::new(),
			secondary: Vec::new(),
		}
	}

	pub fn add_primary(&mut self, q: Queue) {
		self.primary.push(q);
	}

	pub fn add_secondary(&mut self, q: Queue) {
		self.secondary.push(q);
	}

	pub fn available(&self) -> bool {
		!self.primary.is_empty() || !self.secondary.is_empty()
	}

	pub fn best(&self) -> &Queue {
		if !self.primary.is_empty() {
			self.primary.first().unwrap()
		} else {
			self.secondary.first().unwrap()
		}
	}

	pub fn bests(&self) -> &[Queue] {
		if !self.primary.is_empty() { &self.primary } else { &self.secondary }
	}
}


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
