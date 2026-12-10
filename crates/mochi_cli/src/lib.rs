// SPDX-License-Identifier: GPL-3.0-only
//
// This file is licensed under the GNU General Public License version 3 only (GPLv3).
//
// You should have received a copy of the GNU General Public License
// along with Mochi. If not, see <https://www.gnu.org/licenses/>.
//
// Copyright Kadir Aydın


use std::process::exit;
use owo_colors::OwoColorize;

pub mod compile;
pub mod debug;
pub mod export;
pub mod init;
pub mod pack;
mod progress;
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
