// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


//! Studio's connection to a host: in the same process (local mode) or over TCP (remote mode), with the same messages.
//! Replies to [`HostLink::request`] go to the waiting caller; everything else goes to the event callback, on the
//! link's own thread.


use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mochi_editor::{Actor, UserId};

use crate::Host;
use crate::wire::{ClientMsg, HostMsg, Reply};


/// The first line a Studio sends a server, followed by a space and its token.
pub const STUDIO_HANDSHAKE: &str = "MOCHI-STUDIO/1";

const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);


type Waiters = Arc<Mutex<HashMap<u64, Sender<Result<Reply, String>>>>>;

enum Transport {
	Local { host: Arc<Host> },
	Tcp { stream: Mutex<TcpStream> },
}


pub struct HostLink {
	transport: Transport,
	actor: Actor,
	projects: Vec<String>,
	waiters: Waiters,
	next_req: AtomicU64,
}

impl HostLink {
	/// Joins an in-process host as `user`.
	pub fn local(host: Arc<Host>, user: &UserId, on_event: impl Fn(HostMsg) + Send + 'static) -> Result<Self, String> {
		let config = host.user(user).cloned().ok_or_else(|| format!("no user `{user}`"))?;
		let (tx, rx) = mpsc::channel();
		let actor = host.connect(&config, Some(tx));
		let projects = host.projects();
		let waiters = Waiters::default();
		let _ = rx.recv();
		spawn_dispatcher(rx, Arc::clone(&waiters), on_event);
		Ok(Self {
			transport: Transport::Local { host },
			actor,
			projects,
			waiters,
			next_req: AtomicU64::new(1),
		})
	}

	/// Logs in to a `mochi-server`.
	pub fn connect(addr: &str, token: &str, on_event: impl Fn(HostMsg) + Send + 'static) -> Result<Self, String> {
		let mut stream = TcpStream::connect(addr).map_err(|e| format!("Cannot reach {addr}: {e}"))?;
		stream
			.write_all(format!("{STUDIO_HANDSHAKE} {token}\n").as_bytes())
			.map_err(|e| e.to_string())?;
		let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
		stream.set_read_timeout(Some(Duration::from_secs(10))).map_err(|e| e.to_string())?;
		let mut line = String::new();
		reader.read_line(&mut line).map_err(|e| format!("{addr}: {e}"))?;
		let Ok(HostMsg::Welcome { actor, projects }) = serde_json::from_str(&line) else {
			return Err(format!("{addr} refused the login (wrong token?)"));
		};
		stream.set_read_timeout(None).map_err(|e| e.to_string())?;

		let (tx, rx) = mpsc::channel();
		std::thread::Builder::new()
			.name("mochi-link-read".into())
			.spawn(move || {
				let mut line = String::new();
				while reader.read_line(&mut line).is_ok_and(|n| n > 0) {
					match serde_json::from_str::<HostMsg>(line.trim_end()) {
						Ok(msg) => {
							if tx.send(msg).is_err() {
								return;
							}
						}
						Err(e) => mochi_except::mochi_warn!("Bad message from the server: {e}"),
					}
					line.clear();
				}
				let _ = tx.send(HostMsg::Notice {
					text: "Disconnected from the server".into(),
				});
			})
			.map_err(|e| e.to_string())?;
		let waiters = Waiters::default();
		spawn_dispatcher(rx, Arc::clone(&waiters), on_event);
		Ok(Self {
			transport: Transport::Tcp {
				stream: Mutex::new(stream),
			},
			actor,
			projects,
			waiters,
			next_req: AtomicU64::new(1),
		})
	}

	pub fn actor(&self) -> &Actor {
		&self.actor
	}

	pub fn projects(&self) -> &[String] {
		&self.projects
	}

	pub fn is_remote(&self) -> bool {
		matches!(self.transport, Transport::Tcp { .. })
	}

	pub fn next_req(&self) -> u64 {
		self.next_req.fetch_add(1, Ordering::Relaxed)
	}

	pub fn send(&self, msg: ClientMsg) {
		match &self.transport {
			Transport::Local { host } => host.handle(self.actor.session, msg),
			Transport::Tcp { stream } => {
				let Ok(line) = serde_json::to_string(&msg) else { return };
				let mut stream = stream.lock().unwrap_or_else(|e| e.into_inner());
				if let Err(e) = stream.write_all(line.as_bytes()).and_then(|_| stream.write_all(b"\n")) {
					mochi_except::mochi_warn!("Cannot send to the server: {e}");
				}
			}
		}
	}

	/// Sends a request and waits for its reply.
	pub fn request(&self, make: impl FnOnce(u64) -> ClientMsg) -> Result<Reply, String> {
		let req = self.next_req();
		let (tx, rx) = mpsc::channel();
		self.waiters.lock().unwrap_or_else(|e| e.into_inner()).insert(req, tx);
		self.send(make(req));
		let reply = rx.recv_timeout(REQUEST_TIMEOUT).map_err(|_| "The host did not answer".to_string());
		self.waiters.lock().unwrap_or_else(|e| e.into_inner()).remove(&req);
		reply?
	}
}

impl Drop for HostLink {
	fn drop(&mut self) {
		match &self.transport {
			Transport::Local { host } => host.disconnect(self.actor.session),
			Transport::Tcp { stream } => {
				let _ = stream.lock().map(|s| s.shutdown(Shutdown::Both));
			}
		}
	}
}


fn spawn_dispatcher(rx: Receiver<HostMsg>, waiters: Waiters, on_event: impl Fn(HostMsg) + Send + 'static) {
	let _ = std::thread::Builder::new().name("mochi-link-events".into()).spawn(move || {
		for msg in rx {
			if let HostMsg::Reply { req, result } = &msg
				&& let Some(waiter) = waiters.lock().unwrap_or_else(|e| e.into_inner()).remove(req)
			{
				let _ = waiter.send(result.clone());
				continue;
			}
			on_event(msg);
		}
	});
}
