// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpStream};
use std::path::Path;
use std::time::Duration;

use crate::discovery::{discovery_dir, find_studio};
use crate::serve::HANDSHAKE;


/// What `mochi mcp` connects to.
pub enum BridgeTarget<'a> {
	/// A Studio on this machine started with `--mcp`: the newest one, or the one with this project open.
	Local { project: Option<&'a Path> },
	/// A `mochi-server`.
	Remote { addr: &'a str, token: &'a str },
}


/// Connects stdin/stdout to an MCP server and relays messages until either side closes.
pub fn run_stdio_bridge(target: BridgeTarget) -> Result<(), String> {
	let (stream, token) = match target {
		BridgeTarget::Local { project } => connect_local(project)?,
		BridgeTarget::Remote { addr, token } => (
			TcpStream::connect(addr).map_err(|e| format!("cannot reach {addr}: {e}"))?,
			token.to_string(),
		),
	};
	relay(stream, &token)
}

fn connect_local(project: Option<&Path>) -> Result<(TcpStream, String), String> {
	let dir = discovery_dir().ok_or("no user state folder on this platform")?;
	let mut stream = None;
	for (file, info) in find_studio(&dir, project) {
		match TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, info.port)), Duration::from_secs(1)) {
			Ok(s) => {
				stream = Some((s, info));
				break;
			}
			// Left behind by a Studio that did not exit cleanly.
			Err(e) if e.kind() == ErrorKind::ConnectionRefused => {
				let _ = std::fs::remove_file(file);
			}
			Err(_) => {}
		}
	}
	let Some((stream, info)) = stream else {
		let which = project.map_or(String::new(), |p| format!(" with {} open", p.display()));
		return Err(format!(
			"no running Mochi Studio{which} accepts MCP connections; start it with `mochi-studio --mcp`"
		));
	};
	Ok((stream, info.token))
}

fn relay(mut stream: TcpStream, token: &str) -> Result<(), String> {
	stream
		.write_all(format!("{HANDSHAKE} {token}\n").as_bytes())
		.map_err(|e| e.to_string())?;

	let mut to_studio = stream.try_clone().map_err(|e| e.to_string())?;
	std::thread::spawn(move || {
		let stdin = std::io::stdin();
		for line in stdin.lock().lines() {
			let Ok(line) = line else { break };
			if to_studio
				.write_all(line.as_bytes())
				.and_then(|_| to_studio.write_all(b"\n"))
				.is_err()
			{
				break;
			}
		}
		let _ = to_studio.shutdown(Shutdown::Write);
	});

	let mut stdout = std::io::stdout().lock();
	for line in BufReader::new(stream).lines() {
		let line = line.map_err(|e| e.to_string())?;
		stdout
			.write_all(line.as_bytes())
			.and_then(|_| stdout.write_all(b"\n"))
			.and_then(|_| stdout.flush())
			.map_err(|e| e.to_string())?;
	}
	Ok(())
}
