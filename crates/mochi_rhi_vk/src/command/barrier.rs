// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use ash::vk;

use crate::manager::DeviceCompat;


pub fn stage2_to_stage1(s: vk::PipelineStageFlags2) -> vk::PipelineStageFlags {
	let mut out = vk::PipelineStageFlags::empty();
	if s.contains(vk::PipelineStageFlags2::TOP_OF_PIPE) {
		out |= vk::PipelineStageFlags::TOP_OF_PIPE;
	}
	if s.contains(vk::PipelineStageFlags2::DRAW_INDIRECT) {
		out |= vk::PipelineStageFlags::DRAW_INDIRECT;
	}
	if s.contains(vk::PipelineStageFlags2::VERTEX_INPUT) {
		out |= vk::PipelineStageFlags::VERTEX_INPUT;
	}
	if s.contains(vk::PipelineStageFlags2::VERTEX_SHADER) {
		out |= vk::PipelineStageFlags::VERTEX_SHADER;
	}
	if s.contains(vk::PipelineStageFlags2::FRAGMENT_SHADER) {
		out |= vk::PipelineStageFlags::FRAGMENT_SHADER;
	}
	if s.contains(vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS) {
		out |= vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS;
	}
	if s.contains(vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS) {
		out |= vk::PipelineStageFlags::LATE_FRAGMENT_TESTS;
	}
	if s.contains(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT) {
		out |= vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT;
	}
	if s.contains(vk::PipelineStageFlags2::COMPUTE_SHADER) {
		out |= vk::PipelineStageFlags::COMPUTE_SHADER;
	}
	if s.contains(vk::PipelineStageFlags2::TRANSFER) {
		out |= vk::PipelineStageFlags::TRANSFER;
	}
	if s.contains(vk::PipelineStageFlags2::BOTTOM_OF_PIPE) {
		out |= vk::PipelineStageFlags::BOTTOM_OF_PIPE;
	}
	if s.contains(vk::PipelineStageFlags2::HOST) {
		out |= vk::PipelineStageFlags::HOST;
	}
	if s.contains(vk::PipelineStageFlags2::ALL_GRAPHICS) {
		out |= vk::PipelineStageFlags::ALL_GRAPHICS;
	}
	if s.contains(vk::PipelineStageFlags2::ALL_COMMANDS) {
		out |= vk::PipelineStageFlags::ALL_COMMANDS;
	}
	out
}

pub fn access2_to_access1(a: vk::AccessFlags2) -> vk::AccessFlags {
	let mut out = vk::AccessFlags::empty();
	if a.contains(vk::AccessFlags2::SHADER_READ) {
		out |= vk::AccessFlags::SHADER_READ;
	}
	if a.contains(vk::AccessFlags2::SHADER_WRITE) {
		out |= vk::AccessFlags::SHADER_WRITE;
	}
	if a.contains(vk::AccessFlags2::COLOR_ATTACHMENT_READ) {
		out |= vk::AccessFlags::COLOR_ATTACHMENT_READ;
	}
	if a.contains(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE) {
		out |= vk::AccessFlags::COLOR_ATTACHMENT_WRITE;
	}
	if a.contains(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ) {
		out |= vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_READ;
	}
	if a.contains(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE) {
		out |= vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE;
	}
	if a.contains(vk::AccessFlags2::TRANSFER_READ) {
		out |= vk::AccessFlags::TRANSFER_READ;
	}
	if a.contains(vk::AccessFlags2::TRANSFER_WRITE) {
		out |= vk::AccessFlags::TRANSFER_WRITE;
	}
	if a.contains(vk::AccessFlags2::MEMORY_READ) {
		out |= vk::AccessFlags::MEMORY_READ;
	}
	if a.contains(vk::AccessFlags2::MEMORY_WRITE) {
		out |= vk::AccessFlags::MEMORY_WRITE;
	}
	out
}

pub fn cmd_barriers(
	device: &ash::Device,
	cmd: vk::CommandBuffer,
	compat: &DeviceCompat,
	mem_barriers: &[vk::MemoryBarrier2],
	img_barriers: &[vk::ImageMemoryBarrier2],
	dep_flags: vk::DependencyFlags,
) {
	if compat.caps.has_synchronization2_core {
		let dep_info = vk::DependencyInfo::default()
			.dependency_flags(dep_flags)
			.memory_barriers(mem_barriers)
			.image_memory_barriers(img_barriers);
		unsafe {
			device.cmd_pipeline_barrier2(cmd, &dep_info);
		}
	} else if let Some(sync2) = &compat.synchronization2_khr {
		let dep_info = vk::DependencyInfo::default()
			.dependency_flags(dep_flags)
			.memory_barriers(mem_barriers)
			.image_memory_barriers(img_barriers);
		unsafe {
			sync2.cmd_pipeline_barrier2(cmd, &dep_info);
		}
	} else {
		let mut src_stage = vk::PipelineStageFlags::empty();
		let mut dst_stage = vk::PipelineStageFlags::empty();

		let legacy_mem: Vec<vk::MemoryBarrier> = mem_barriers
			.iter()
			.map(|m| {
				src_stage |= stage2_to_stage1(m.src_stage_mask);
				dst_stage |= stage2_to_stage1(m.dst_stage_mask);
				vk::MemoryBarrier::default()
					.src_access_mask(access2_to_access1(m.src_access_mask))
					.dst_access_mask(access2_to_access1(m.dst_access_mask))
			})
			.collect();

		let legacy_img: Vec<vk::ImageMemoryBarrier> = img_barriers
			.iter()
			.map(|b| {
				src_stage |= stage2_to_stage1(b.src_stage_mask);
				dst_stage |= stage2_to_stage1(b.dst_stage_mask);
				vk::ImageMemoryBarrier::default()
					.src_access_mask(access2_to_access1(b.src_access_mask))
					.dst_access_mask(access2_to_access1(b.dst_access_mask))
					.old_layout(b.old_layout)
					.new_layout(b.new_layout)
					.src_queue_family_index(b.src_queue_family_index)
					.dst_queue_family_index(b.dst_queue_family_index)
					.image(b.image)
					.subresource_range(b.subresource_range)
			})
			.collect();

		if src_stage.is_empty() {
			src_stage = vk::PipelineStageFlags::TOP_OF_PIPE;
		}
		if dst_stage.is_empty() {
			dst_stage = vk::PipelineStageFlags::BOTTOM_OF_PIPE;
		}

		unsafe {
			device.cmd_pipeline_barrier(cmd, src_stage, dst_stage, dep_flags, &legacy_mem, &[], &legacy_img);
		}
	}
}
