/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::debug_assert_matches;

use crate::{Format, Image2, LoadOp, StoreOp, View2};


/// Color Attachment
#[derive(Clone)]
pub struct ColorAttachment<'a> {
	pub image: &'a dyn Image2,
	pub view: &'a dyn View2,
	pub format: Format,
	pub resolve: Option<(&'a dyn Image2, &'a dyn View2)>,
	pub load_op: LoadOp,
	pub store_op: StoreOp,
	pub clear_color: [f32; 4],
}

impl<'a> ColorAttachment<'a> {
  pub fn builder(image: &'a dyn Image2, view: &'a dyn View2, format: Format) -> ColorAttachmentBuilder<'a> {
    ColorAttachmentBuilder::new(image, view, format)
  }
}


pub struct ColorAttachmentBuilder<'a> {
	pub image: &'a dyn Image2,
	pub view: &'a dyn View2,
	pub format: Format,
	pub resolve: Option<(&'a dyn Image2, &'a dyn View2)>,
	pub load_op: Option<LoadOp>,
	pub store_op: Option<StoreOp>,
	pub clear_color: Option<[f32; 4]>,
}

impl<'a> ColorAttachmentBuilder<'a> {
	pub fn new(image: &'a dyn Image2, view: &'a dyn View2, format: Format) -> Self {
		Self {
			image,
			view,
			format,
			resolve: None,
			load_op: None,
			store_op: None,
			clear_color: None,
		}
	}

  pub fn build(self) -> ColorAttachment<'a> {
    ColorAttachment {
      image: self.image,
      view: self.view,
      format: self.format,
      resolve: self.resolve,
      load_op: self.load_op.unwrap_or(LoadOp::DontCare),
      store_op: self.store_op.unwrap_or(StoreOp::DontCare),
      clear_color: self.clear_color.unwrap_or([0.0; 4]),
    }
  }

  
	pub fn resolve(mut self, image: &'a dyn Image2, view: &'a dyn View2) -> Self {
		debug_assert!(self.resolve.is_none());
    self.resolve = Some((image, view));
		self
	}

	pub fn load_op(mut self, load_op: LoadOp) -> Self {
		debug_assert_matches!(self.load_op, None);
    self.load_op = Some(load_op);
		self
	}

	pub fn store_op(mut self, store_op: StoreOp) -> Self {
		debug_assert_matches!(self.store_op, None);
    self.store_op = Some(store_op);
		self
	}

	pub fn clear_color(mut self, clear_color: [f32; 4]) -> Self {
    debug_assert_matches!(self.clear_color, None);
		self.clear_color = Some(clear_color);
		self
	}
}



/// Depth Attachment
#[derive(Clone)]
pub struct DepthAttachment<'a> {
	pub image: &'a dyn Image2,
	pub view: &'a dyn View2,
	pub format: Format,
	pub resolve: Option<(&'a dyn Image2, &'a dyn View2)>,
	pub load_op: LoadOp,
	pub store_op: StoreOp,
	pub clear_depth: f32,
	pub clear_stencil: u32,
	pub read_only: bool,
}

impl<'a> DepthAttachment<'a> {
  pub fn builder(image: &'a dyn Image2, view: &'a dyn View2, format: Format) -> DepthAttachmentBuilder<'a> {
    DepthAttachmentBuilder::new(image, view, format)
  }
}


pub struct DepthAttachmentBuilder<'a> {
	pub image: &'a dyn Image2,
	pub view: &'a dyn View2,
	pub format: Format,
	pub resolve: Option<(&'a dyn Image2, &'a dyn View2)>,
	pub load_op: Option<LoadOp>,
	pub store_op: Option<StoreOp>,
	pub clear_depth: Option<f32>,
	pub clear_stencil: Option<u32>,
	pub read_only: Option<bool>,
}

impl<'a> DepthAttachmentBuilder<'a> {
	pub fn new(image: &'a dyn Image2, view: &'a dyn View2, format: Format) -> Self {
		Self {
			image,
			view,
			format,
			resolve: None,
			load_op: None,
			store_op: None,
			clear_depth: None,
			clear_stencil: None,
			read_only: None,
		}
	}

  pub fn build(self) -> DepthAttachment<'a> {
    DepthAttachment {
      image: self.image,
      view: self.view,
      format: self.format,
      resolve: self.resolve,
      load_op: self.load_op.unwrap_or(LoadOp::DontCare),
      store_op: self.store_op.unwrap_or(StoreOp::DontCare),
      clear_depth: self.clear_depth.unwrap_or(1.0),
      clear_stencil: self.clear_stencil.unwrap_or(0),
      read_only: self.read_only.unwrap_or(false),
    }
  }


	pub fn resolve(mut self, image: &'a dyn Image2, view: &'a dyn View2) -> Self {
		debug_assert!(self.resolve.is_none());
    self.resolve = Some((image, view));
		self
	}

	pub fn load_op(mut self, load_op: LoadOp) -> Self {
		debug_assert_matches!(self.load_op, None);
    self.load_op = Some(load_op);
		self
	}

	pub fn store_op(mut self, store_op: StoreOp) -> Self {
		debug_assert_matches!(self.store_op, None);
    self.store_op = Some(store_op);
		self
	}

	pub fn clear_depth(mut self, clear_depth: f32) -> Self {
		debug_assert_matches!(self.clear_depth, None);
    self.clear_depth = Some(clear_depth);
		self
	}

	pub fn clear_stencil(mut self, clear_stencil: u32) -> Self {
		debug_assert_matches!(self.clear_stencil, None);
    self.clear_stencil = Some(clear_stencil);
		self
	}

	pub fn read_only(mut self, read_only: bool) -> Self {
		debug_assert_matches!(self.read_only, None);
    self.read_only = Some(read_only);
		self
	}
}
