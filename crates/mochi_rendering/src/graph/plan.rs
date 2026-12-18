// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use super::TextureDesc;


/// A pass as the planner sees it: resource indices only.
#[derive(Clone, Debug, Default)]
pub struct PlanPass {
	pub reads: Vec<usize>,
	pub writes: Vec<usize>,
	pub keep: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PlanResource {
	Transient(TextureDesc),
	/// Outlives the frame (an imported target or a history texture): its writers always run.
	Root,
	Marker,
}

/// The outcome of planning a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
	/// The passes that run, in order.
	pub order: Vec<usize>,
	/// For each resource, the pool entry backing it (transient textures that are used only).
	pub assignment: Vec<Option<usize>>,
	/// Pool entries to create, appended after the existing ones.
	pub new_entries: Vec<TextureDesc>,
}

impl Plan {
	/// `pool` lists the descriptions of the pool entries that already exist, in entry order.
	pub fn new(passes: &[PlanPass], resources: &[PlanResource], pool: &[TextureDesc]) -> Self {
		let order = live_passes(passes, resources);

		let mut lifetime: Vec<Option<(usize, usize)>> = vec![None; resources.len()];
		for (step, &pass) in order.iter().enumerate() {
			for &r in passes[pass].reads.iter().chain(&passes[pass].writes) {
				if matches!(resources[r], PlanResource::Transient(_)) {
					let span = lifetime[r].get_or_insert((step, step));
					span.1 = step;
				}
			}
		}

		let mut by_first_use: Vec<usize> = (0..resources.len()).filter(|&r| lifetime[r].is_some()).collect();
		by_first_use.sort_by_key(|&r| (lifetime[r].map(|l| l.0), r));

		let mut entries: Vec<TextureDesc> = pool.to_vec();
		let mut busy_until: Vec<Option<usize>> = vec![None; entries.len()];
		let mut assignment = vec![None; resources.len()];
		for r in by_first_use {
			let PlanResource::Transient(desc) = resources[r] else { continue };
			let (first, last) = lifetime[r].unwrap_or_default();
			let free = (0..entries.len()).find(|&e| entries[e] == desc && busy_until[e].is_none_or(|end| end < first));
			let entry = free.unwrap_or_else(|| {
				entries.push(desc);
				busy_until.push(None);
				entries.len() - 1
			});
			busy_until[entry] = Some(last);
			assignment[r] = Some(entry);
		}

		Self { order, assignment, new_entries: entries[pool.len()..].to_vec() }
	}
}

/// Walks the passes backwards: a pass runs when it is kept, writes a root, or writes something a later running pass
/// reads. Writing a resource satisfies the readers after it, so an earlier writer is only needed if this one also
/// reads it (a load).
fn live_passes(passes: &[PlanPass], resources: &[PlanResource]) -> Vec<usize> {
	let mut wanted = vec![false; resources.len()];
	let mut live = vec![false; passes.len()];
	for (i, pass) in passes.iter().enumerate().rev() {
		let needed = pass.keep || pass.writes.iter().any(|&w| wanted[w] || resources[w] == PlanResource::Root);
		if !needed {
			continue;
		}
		live[i] = true;
		for &w in &pass.writes {
			wanted[w] = false;
		}
		for &r in &pass.reads {
			wanted[r] = true;
		}
	}
	(0..passes.len()).filter(|&i| live[i]).collect()
}


#[cfg(test)]
mod tests {
	use super::*;
	use mochi_rhi::Format;

	fn pass(reads: &[usize], writes: &[usize]) -> PlanPass {
		PlanPass { reads: reads.to_vec(), writes: writes.to_vec(), keep: false }
	}

	fn tex(w: u32) -> PlanResource {
		PlanResource::Transient(TextureDesc::new(w, w, Format::V4Float16))
	}

	#[test]
	fn passes_nothing_reads_are_skipped() {
		// 0: scene -> 1: bloom (unused) ; 2: tonemap reads scene -> output
		let resources = [tex(8), tex(8), PlanResource::Root];
		let passes = [pass(&[], &[0]), pass(&[0], &[1]), pass(&[0], &[2])];
		let plan = Plan::new(&passes, &resources, &[]);
		assert_eq!(plan.order, vec![0, 2]);
		assert_eq!(plan.assignment[1], None);
	}

	#[test]
	fn a_load_keeps_the_earlier_writer_and_a_clear_does_not() {
		let resources = [tex(8), PlanResource::Root];
		// 0 writes A, 1 clears A again, 2 reads A into the output: 0 is dead.
		let cleared = [pass(&[], &[0]), pass(&[], &[0]), pass(&[0], &[1])];
		assert_eq!(Plan::new(&cleared, &resources, &[]).order, vec![1, 2]);
		// Same, but 1 loads A (modify): 0 is needed.
		let loaded = [pass(&[], &[0]), pass(&[0], &[0]), pass(&[0], &[1])];
		assert_eq!(Plan::new(&loaded, &resources, &[]).order, vec![0, 1, 2]);
	}

	#[test]
	fn textures_with_disjoint_lifetimes_share_an_entry() {
		// a -> b -> c -> output, all the same size: a and c never live at the same time.
		let resources = [tex(8), tex(8), tex(8), PlanResource::Root];
		let passes = [pass(&[], &[0]), pass(&[0], &[1]), pass(&[1], &[2]), pass(&[2], &[3])];
		let plan = Plan::new(&passes, &resources, &[]);
		assert_eq!(plan.assignment[0], plan.assignment[2]);
		assert_ne!(plan.assignment[0], plan.assignment[1]);
		assert_eq!(plan.new_entries.len(), 2);
	}

	#[test]
	fn existing_entries_are_reused_and_other_sizes_are_not_shared() {
		let desc = TextureDesc::new(8, 8, Format::V4Float16);
		let resources = [tex(8), tex(16), PlanResource::Root];
		let passes = [pass(&[], &[0]), pass(&[0], &[1]), pass(&[1], &[2])];
		let plan = Plan::new(&passes, &resources, &[desc]);
		assert_eq!(plan.assignment[0], Some(0));
		assert_eq!(plan.assignment[1], Some(1));
		assert_eq!(plan.new_entries, vec![TextureDesc::new(16, 16, Format::V4Float16)]);
	}

	#[test]
	fn kept_passes_and_markers_order_work_outside_the_graph() {
		// 0 culls lights into a buffer (marker), 1 reads it while writing the output; 2 is kept with no readers.
		let resources = [PlanResource::Marker, PlanResource::Root, PlanResource::Marker];
		let mut kept = pass(&[], &[2]);
		kept.keep = true;
		let passes = [pass(&[], &[0]), pass(&[0], &[1]), kept];
		assert_eq!(Plan::new(&passes, &resources, &[]).order, vec![0, 1, 2]);
	}
}
