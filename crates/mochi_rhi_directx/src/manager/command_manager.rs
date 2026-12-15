// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::sync::{
	Arc, Mutex,
	atomic::{AtomicU64, Ordering},
};

use mochi_rhi::{Command, CommandManager, CommandState, RhiError, RhiResult};
use windows::Win32::{
	Graphics::Direct3D12::{
		D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_SIGNATURE_DESC, D3D12_FENCE_FLAG_NONE, D3D12_INDIRECT_ARGUMENT_DESC,
		D3D12_INDIRECT_ARGUMENT_TYPE, D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH, D3D12_INDIRECT_ARGUMENT_TYPE_DRAW,
		D3D12_INDIRECT_ARGUMENT_TYPE_DRAW_INDEXED, ID3D12CommandAllocator, ID3D12CommandList, ID3D12CommandQueue,
		ID3D12CommandSignature, ID3D12Device, ID3D12Fence, ID3D12GraphicsCommandList,
	},
	System::Threading::{CreateEventW, INFINITE, WaitForSingleObject},
};

use crate::{BindlessHeaps, DxCommand, SendHandle};


pub struct DxCommandManager {
	device: ID3D12Device,
	queue: ID3D12CommandQueue,
	bindless: Arc<BindlessHeaps>,
	fence: ID3D12Fence,
	fence_value: AtomicU64,
	fence_event: Mutex<SendHandle>,
	draw_sig: ID3D12CommandSignature,
	draw_indexed_sig: ID3D12CommandSignature,
	dispatch_sig: ID3D12CommandSignature,
}

impl DxCommandManager {
	pub fn new(device: ID3D12Device, queue: ID3D12CommandQueue, bindless: Arc<BindlessHeaps>) -> RhiResult<Self> {
		let fence: ID3D12Fence = unsafe {
			device
				.CreateFence(0, D3D12_FENCE_FLAG_NONE)
				.map_err(|e| RhiError::InitializationFailed(format!("D3D12 CreateFence failed: {e}")))?
		};
		let event = unsafe {
			CreateEventW(None, false, false, None)
				.map_err(|e| RhiError::InitializationFailed(format!("Win32 CreateEventW failed: {e}")))?
		};

		let draw_sig = create_indirect_sig(&device, D3D12_INDIRECT_ARGUMENT_TYPE_DRAW, 16)?;
		let draw_indexed_sig = create_indirect_sig(&device, D3D12_INDIRECT_ARGUMENT_TYPE_DRAW_INDEXED, 20)?;
		let dispatch_sig = create_indirect_sig(&device, D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH, 12)?;

		Ok(Self {
			device,
			queue,
			bindless,
			fence,
			fence_value: AtomicU64::new(0),
			fence_event: Mutex::new(SendHandle(event)),
			draw_sig,
			draw_indexed_sig,
			dispatch_sig,
		})
	}
}

fn create_indirect_sig(device: &ID3D12Device, arg_type: D3D12_INDIRECT_ARGUMENT_TYPE, stride: u32) -> RhiResult<ID3D12CommandSignature> {
	let arg = D3D12_INDIRECT_ARGUMENT_DESC {
		Type: arg_type,
		..Default::default()
	};
	let desc = D3D12_COMMAND_SIGNATURE_DESC {
		ByteStride: stride,
		NumArgumentDescs: 1,
		pArgumentDescs: &arg,
		NodeMask: 0,
	};
	let mut sig: Option<ID3D12CommandSignature> = None;
	unsafe {
		device
			.CreateCommandSignature(&desc, None, &mut sig)
			.map_err(|e| RhiError::InitializationFailed(format!("D3D12 CreateCommandSignature failed: {e}")))?;
	}
	sig.ok_or_else(|| RhiError::InitializationFailed("D3D12 CreateCommandSignature returned null".to_string()))
}

impl CommandManager for DxCommandManager {
	fn allocate_graphics_command(&self) -> RhiResult<Box<dyn Command>> {
		let allocator: ID3D12CommandAllocator = unsafe {
			self.device
				.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)
				.map_err(|e| RhiError::ResourceCreation(format!("D3D12 CreateCommandAllocator failed: {e}")))?
		};
		let list: ID3D12GraphicsCommandList = unsafe {
			self.device
				.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)
				.map_err(|e| RhiError::ResourceCreation(format!("D3D12 CreateCommandList failed: {e}")))?
		};
		unsafe {
			let _ = list.Close();
		}
		Ok(Box::new(DxCommand {
			allocator,
			list,
			bindless: self.bindless.clone(),
			draw_sig: self.draw_sig.clone(),
			draw_indexed_sig: self.draw_indexed_sig.clone(),
			dispatch_sig: self.dispatch_sig.clone(),
			state: CommandState::Initial,
		}))
	}

	fn submit(&self, cmd: &dyn Command) {
		if let Some(dx) = cmd.as_any().downcast_ref::<DxCommand>() {
			let list: ID3D12CommandList = dx.list.clone().into();
			let lists = [Some(list)];
			unsafe {
				self.queue.ExecuteCommandLists(&lists);
			}
		}
	}

	fn submit_sync(&self, cmd: &dyn Command) {
		self.submit(cmd);
		let val = self.fence_value.fetch_add(1, Ordering::SeqCst) + 1;
		let event = self.fence_event.lock().unwrap();
		unsafe {
			if self.queue.Signal(&self.fence, val).is_ok() && self.fence.GetCompletedValue() < val {
				let _ = self.fence.SetEventOnCompletion(val, event.0);
				WaitForSingleObject(event.0, INFINITE);
			}
		}
	}
}
