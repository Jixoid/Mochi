/*
	This file is part of QAOS

	This file is licensed under the GNU General Public License version 3 (GPL3).

	You should have received a copy of the GNU General Public License
	along with QAOS. If not, see <https://www.gnu.org/licenses/>.

	Copyright (c) 2025-2026 by Kadir Aydın.
*/


use std::process::exit;
use owo_colors::OwoColorize;

pub mod compile;
pub mod debug;
pub mod export;
pub mod init;
pub mod pack;
pub mod run;
pub mod unpack;

macro_rules! exit_panic {
	($($arg:tt)+) => {
		$crate::exit_panic_impl(format_args!($($arg)+))
	};
}

pub(crate) use exit_panic;

pub(crate) fn exit_panic_impl(args: std::fmt::Arguments) -> ! {
	eprintln!("{}{} {}", "error".red().bold(), ":".bright_black(), args);
	exit(1);
}
