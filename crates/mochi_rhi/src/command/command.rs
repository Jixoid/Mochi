/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use mochi_math::Vec4;

use crate::{AsAny, CommandState, RecordCompute, RecordGraphics, RenderTarget};


pub trait Command: AsAny + Send {
	fn state(&self) -> CommandState;

	fn begin(&mut self);
	fn end(&mut self);

	fn begin_graphics(&mut self, target: &dyn RenderTarget, clear_color: Option<Vec4<f32>>) -> &mut dyn RecordGraphics;
	fn end_graphics(&mut self, target: &dyn RenderTarget);

	fn begin_compute(&mut self) -> &mut dyn RecordCompute;
	fn end_compute(&mut self);
}

impl dyn Command + '_ {
	pub fn record<R>(&mut self, f: impl FnOnce(&mut dyn Command) -> R) -> R {
		self.begin();
		let res = f(self);
		self.end();
		res
	}

	pub fn record_graphics<R>(
		&mut self,
		target: &dyn RenderTarget,
		clear_color: Option<Vec4<f32>>,
		f: impl FnOnce(&mut dyn RecordGraphics) -> R,
	) -> R {
		let res = {
			let rec = self.begin_graphics(target, clear_color);
			f(rec)
		};
		self.end_graphics(target);
		res
	}

	pub fn record_compute<R>(&mut self, f: impl FnOnce(&mut dyn RecordCompute) -> R) -> R {
		let res = {
			let rec = self.begin_compute();
			f(rec)
		};
		self.end_compute();
		res
	}
}
