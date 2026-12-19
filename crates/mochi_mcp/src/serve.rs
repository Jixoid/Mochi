// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, Write};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::Backend;
use crate::protocol::{Session, handle_line};


/// The first line an MCP client sends a Mochi server, followed by a space and its token.
pub const HANDSHAKE: &str = "MOCHI-MCP/1";


/// Answers JSON-RPC lines from `reader` until it closes. The handshake is already read.
pub fn serve(mut reader: impl BufRead, mut writer: impl Write, backend: &dyn Backend) -> std::io::Result<()> {
	let mut session = Session::default();
	let mut line = String::new();
	let result = loop {
		line.clear();
		match reader.read_line(&mut line) {
			Ok(0) => break Ok(()),
			Ok(_) => {}
			Err(e) => break Err(e),
		}
		if line.trim().is_empty() {
			continue;
		}
		if let Some(response) = handle_line(backend, &mut session, line.trim_end())
			&& let Err(e) = writer
				.write_all(response.as_bytes())
				.and_then(|_| writer.write_all(b"\n"))
				.and_then(|_| writer.flush())
		{
			break Err(e);
		}
	};
	backend.closed();
	result
}


/// Compares tokens without stopping at the first difference.
pub fn same_token(a: &str, b: &str) -> bool {
	a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// 128 random bits as hex. `RandomState` is seeded from the OS per instance, enough for a token.
pub fn new_token() -> String {
	let part = |salt: u64| {
		let mut h = std::collections::hash_map::RandomState::new().build_hasher();
		h.write_u64(salt);
		h.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
		h.finish()
	};
	format!("{:016x}{:016x}", part(1), part(u64::from(std::process::id())))
}


#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn tokens_differ_and_compare() {
		let a = new_token();
		assert_ne!(a, new_token());
		assert_eq!(a.len(), 32);
		assert!(same_token(&a, &a.clone()));
		assert!(!same_token(&a, "x"));
	}
}
