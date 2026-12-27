//! Development servers the user shared with the paired phone. A server is reachable only while its port is in this list: the
//! phone turns a connection into a pipe to it (`tunnel`), so HTTP, server-sent events and WebSockets work as they are. Taking a
//! port off the list closes its pipes at once. The list is kept in memory only and ends with the server that owns it.

use rustls::{ServerConnection, StreamOwned};
use serde_json::{json, Value};
use std::{
  collections::BTreeMap,
  io::{self, Read, Write as _},
  net::{Shutdown, TcpStream},
  sync::{Arc, Mutex, MutexGuard, PoisonError},
  thread,
  time::Duration,
};

/// The most pipes open at once. A browser uses a handful per page; the oldest gives way to a new one, which also clears those of
/// a phone that lost the network without closing them.
pub const TUNNELS: usize = 32;

/// The most bytes taken from one side before they are passed on.
const CHUNK: usize = 16 * 1024;

/// How long a write to the phone or the shared server may stall.
const WRITE_PATIENCE: Duration = Duration::from_secs(30);

/// Why a pipe is refused.
const NOT_SHARED: &str = "This server is not shared. Share it in Settings → Mobile on your computer.";

/// Why a shared server cannot be reached.
const NOT_LISTENING: &str = "Nothing answers on this port of your computer. Start the server again.";

/// Both ends of one pipe, kept so that it can be closed from outside.
struct Ends {
  number: u64,
  port: u16,
  phone: TcpStream,
  server: TcpStream,
}

// Closing a pipe.
impl Ends {
  /// Ends both directions, which wakes the threads that read them.
  fn close(&self) {
    let _ = self.phone.shutdown(Shutdown::Both);
    let _ = self.server.shutdown(Shutdown::Both);
  }
}

/// What is shared and what is piped.
#[derive(Default)]
struct State {
  /// The shared ports with what the phone calls them.
  shared: BTreeMap<u16, String>,
  /// The open pipes, oldest first.
  open: Vec<Ends>,
  /// The number of the next pipe.
  next: u64,
}

/// The shared development servers of a running server; clones are the same list.
#[derive(Clone, Default)]
pub struct Previews(Arc<Mutex<State>>);

// Sharing and revoking.
impl Previews {
  /// The list, which stays usable after a panic elsewhere.
  fn state(&self) -> MutexGuard<'_, State> {
    self.0.lock().unwrap_or_else(PoisonError::into_inner)
  }

  /// Lets paired phones reach the server on this port of this computer, under this name.
  pub fn share(&self, port: u16, name: String) {
    self.state().shared.insert(port, name);
  }

  /// Takes a server off the list and closes the pipes to it.
  pub fn revoke(&self, port: u16) {
    let mut state = self.state();
    state.shared.remove(&port);
    state.open.retain(|ends| {
      if ends.port == port {
        ends.close();
      }
      ends.port != port
    });
  }

  /// Revokes everything.
  pub fn clear(&self) {
    let mut state = self.state();
    state.shared.clear();
    for ends in state.open.drain(..) {
      ends.close();
    }
  }

  /// The shared ports with their names, lowest first.
  pub fn shared(&self) -> Vec<(u16, String)> {
    self.state().shared.iter().map(|(port, name)| (*port, name.clone())).collect()
  }

  /// The number of open pipes.
  pub(crate) fn tunnels(&self) -> usize {
    self.state().open.len()
  }

  /// The list as the phone is told it.
  pub(crate) fn list(&self) -> Value {
    let servers: Vec<Value> = self.shared().into_iter().map(|(port, name)| json!({ "port": port, "name": name })).collect();
    json!({ "previews": servers })
  }

  /// Connects to a shared server for the phone on this socket, or says why not.
  pub(crate) fn open(&self, port: u16, phone: &TcpStream) -> Result<Pipe, &'static str> {
    if !self.state().shared.contains_key(&port) {
      return Err(NOT_SHARED);
    }
    // `localhost` tries both address families, since a development server may listen on one only. Connected outside the lock.
    let server = TcpStream::connect(("localhost", port)).map_err(|_| NOT_LISTENING)?;
    let _ = server.set_write_timeout(Some(WRITE_PATIENCE));
    let (Ok(phone), Ok(kept)) = (phone.try_clone(), server.try_clone()) else { return Err(NOT_LISTENING) };
    let mut state = self.state();
    // It may have been revoked while connecting.
    if !state.shared.contains_key(&port) {
      return Err(NOT_SHARED);
    }
    if state.open.len() >= TUNNELS {
      state.open.remove(0).close();
    }
    let number = state.next;
    state.next += 1;
    state.open.push(Ends { number, port, phone, server: kept });
    Ok(Pipe { previews: self.clone(), number, server })
  }
}

/// One admitted pipe, taken off the list when dropped.
pub(crate) struct Pipe {
  previews: Previews,
  number: u64,
  server: TcpStream,
}

// Ending a pipe.
impl Drop for Pipe {
  /// Forgets the pipe and closes what is left of it.
  fn drop(&mut self) {
    self.previews.state().open.retain(|ends| {
      if ends.number == self.number {
        ends.close();
      }
      ends.number != self.number
    });
  }
}

/// The TLS session of a pipe. Both directions need it, so it is locked only to turn bytes into other bytes, never while waiting.
struct Session {
  tls: Mutex<ServerConnection>,
  /// The socket to the phone. Holding it while taking bytes from the session keeps records in their order.
  phone: Mutex<TcpStream>,
}

// The directions of a pipe.
impl Session {
  /// The TLS state.
  fn tls(&self) -> MutexGuard<'_, ServerConnection> {
    self.tls.lock().unwrap_or_else(PoisonError::into_inner)
  }

  /// Sends what the session has ready, after `add` has put into it what there is to say.
  fn send(&self, phone: &mut TcpStream, add: impl FnOnce(&mut ServerConnection) -> io::Result<()>) -> io::Result<()> {
    let mut bytes = Vec::new();
    {
      let mut tls = self.tls();
      add(&mut tls)?;
      while tls.wants_write() {
        tls.write_tls(&mut bytes)?;
      }
    }
    phone.write_all(&bytes)
  }

  /// Passes on what the shared server says until it closes.
  fn to_phone(&self, mut server: TcpStream) {
    let mut chunk = vec![0; CHUNK];
    while let Ok(read @ 1..) = server.read(&mut chunk) {
      let mut phone = self.phone.lock().unwrap_or_else(PoisonError::into_inner);
      if self.send(&mut phone, |tls| tls.writer().write_all(&chunk[..read])).is_err() {
        break;
      }
    }
    let mut phone = self.phone.lock().unwrap_or_else(PoisonError::into_inner);
    let _ = self.send(&mut phone, |tls| {
      tls.send_close_notify();
      Ok(())
    });
    let _ = phone.shutdown(Shutdown::Both);
  }

  /// Passes on what the phone sends until it closes.
  fn to_server(&self, mut phone: TcpStream, server: &mut TcpStream) -> io::Result<()> {
    let mut chunk = vec![0; CHUNK];
    loop {
      let read = phone.read(&mut chunk)?;
      if read == 0 {
        return Ok(());
      }
      let mut input = &chunk[..read];
      while !input.is_empty() {
        let mut plain = Vec::new();
        let closed = {
          let mut tls = self.tls();
          tls.read_tls(&mut input)?;
          let state = tls.process_new_packets().map_err(io::Error::other)?;
          drain(&mut tls, &mut plain)?;
          state.peer_has_closed()
        };
        server.write_all(&plain)?;
        if closed {
          return Ok(());
        }
      }
      // Answers of TLS itself. When the other direction holds the socket, it sends them with what it writes.
      if let Ok(mut phone) = self.phone.try_lock() {
        self.send(&mut phone, |_| Ok(()))?;
      }
    }
  }
}

/// Takes all the text the session has decrypted.
fn drain(tls: &mut ServerConnection, into: &mut Vec<u8>) -> io::Result<()> {
  match tls.reader().read_to_end(into) {
    Ok(_) => Ok(()),
    Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(()),
    Err(error) => Err(error),
  }
}

// Running a pipe.
impl Pipe {
  /// Passes bytes both ways on two threads until either side ends. `early` is what the phone sent before the pipe was open.
  pub(crate) fn run(mut self, stream: StreamOwned<ServerConnection, TcpStream>, early: &[u8]) -> io::Result<()> {
    let StreamOwned { conn: mut tls, sock: phone } = stream;
    // A quiet WebSocket is normal, so reading waits for as long as it takes.
    phone.set_read_timeout(None)?;
    phone.set_write_timeout(Some(WRITE_PATIENCE))?;
    let mut first = early.to_vec();
    drain(&mut tls, &mut first)?;
    self.server.write_all(&first)?;
    let session = Arc::new(Session { tls: Mutex::new(tls), phone: Mutex::new(phone.try_clone()?) });
    let replies = self.server.try_clone()?;
    let sending = session.clone();
    let back = thread::Builder::new().name("remote-tunnel".into()).spawn(move || sending.to_phone(replies))?;
    let result = session.to_server(phone, &mut self.server);
    // Wakes the other direction.
    let _ = self.server.shutdown(Shutdown::Both);
    let _ = back.join();
    result
  }
}
