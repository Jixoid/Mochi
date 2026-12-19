// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! The host's TCP port. A connection's first line says what it is and who: `MOCHI-STUDIO/1 <token>` for Studio,
//! `MOCHI-MCP/1 <token>` for an MCP client; the rest is JSON lines.


use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use mochi_except::{mochi_log, mochi_warn};

use crate::Host;
use crate::link::STUDIO_HANDSHAKE;
use crate::mcp::McpSession;
use crate::wire::ClientMsg;


const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);


/// Which clients a listener lets in.
#[derive(Clone, Copy, Debug)]
pub struct Accept {
	pub studios: bool,
	pub mcp: bool,
}


/// A listening port; stops accepting when dropped (open connections run on).
pub struct Listener {
	addr: SocketAddr,
	stop: Arc<AtomicBool>,
}

impl Listener {
	pub fn start(host: Arc<Host>, addr: &str, accept: Accept) -> Result<Self, String> {
		let listener = TcpListener::bind(addr).map_err(|e| format!("Cannot listen on {addr}: {e}"))?;
		let addr = listener.local_addr().map_err(|e| e.to_string())?;
		let stop = Arc::new(AtomicBool::new(false));
		let accept_stop = Arc::clone(&stop);
		std::thread::Builder::new()
			.name("mochi-host-accept".into())
			.spawn(move || {
				for stream in listener.incoming() {
					if accept_stop.load(Ordering::SeqCst) {
						break;
					}
					let Ok(stream) = stream else { continue };
					let host = Arc::clone(&host);
					let _ = std::thread::Builder::new().name("mochi-host-conn".into()).spawn(move || {
						if let Err(e) = serve(stream, &host, accept) {
							mochi_warn!("Connection closed: {e}");
						}
					});
				}
			})
			.map_err(|e| e.to_string())?;
		mochi_log!("Listening on {addr}");
		Ok(Self { addr, stop })
	}

	pub fn addr(&self) -> SocketAddr {
		self.addr
	}
}

impl Drop for Listener {
	fn drop(&mut self) {
		self.stop.store(true, Ordering::SeqCst);
		let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(200));
	}
}


fn serve(stream: TcpStream, host: &Arc<Host>, accept: Accept) -> std::io::Result<()> {
	stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
	let mut reader = BufReader::new(stream.try_clone()?);
	let mut first = String::new();
	reader.read_line(&mut first)?;
	reader.get_ref().set_read_timeout(None)?;
	let refused = |why: &str| std::io::Error::new(std::io::ErrorKind::PermissionDenied, why.to_string());
	let (kind, token) = first.trim_end().split_once(' ').ok_or_else(|| refused("bad handshake"))?;
	let user = host.user_by_token(token.trim()).cloned().ok_or_else(|| refused("unknown token"))?;
	match kind {
		mochi_mcp::HANDSHAKE if accept.mcp => {
			let session = McpSession::start(Arc::clone(host), &user);
			mochi_mcp::serve(reader, stream, &session)
		}
		STUDIO_HANDSHAKE if accept.studios => serve_studio(reader, stream, host, &user),
		_ => Err(refused("this port does not take that kind of client")),
	}
}

fn serve_studio(
	mut reader: BufReader<TcpStream>,
	stream: TcpStream,
	host: &Arc<Host>,
	user: &crate::config::UserConfig,
) -> std::io::Result<()> {
	let (tx, rx) = mpsc::channel();
	let actor = host.connect(user, Some(tx));
	let mut writer = stream.try_clone()?;
	let writer_thread = std::thread::spawn(move || {
		for msg in rx {
			let Ok(line) = serde_json::to_string(&msg) else { continue };
			if writer.write_all(line.as_bytes()).and_then(|_| writer.write_all(b"\n")).is_err() {
				break;
			}
		}
	});
	let mut line = String::new();
	let result = loop {
		line.clear();
		match reader.read_line(&mut line) {
			Ok(0) => break Ok(()),
			Ok(_) => match serde_json::from_str::<ClientMsg>(line.trim_end()) {
				Ok(msg) => host.handle(actor.session, msg),
				Err(e) => mochi_warn!("Bad message from {}: {e}", actor.label()),
			},
			Err(e) => break Err(e),
		}
	};
	host.disconnect(actor.session);
	let _ = stream.shutdown(std::net::Shutdown::Both);
	let _ = writer_thread.join();
	result
}
