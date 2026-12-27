//! Listens for paired phones. Each connection has a thread of its own that reads a request, waits for the application's answer and
//! writes it, so there is never more than one request per connection in flight. A connection that watches a conversation is
//! written to from then on: its thread sleeps until the application signals a change, so a quiet conversation costs a ping.

use crate::{review::fingerprint, Call, Identity, Method, CAPABILITIES, OLDEST_PHONE_VERSION, PROTOCOL_VERSION};
use ring::digest;
use rustls::{
  pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
  ServerConfig, ServerConnection, StreamOwned,
};
use serde_json::{json, Map, Value};
use std::{
  collections::HashMap,
  io::{self, BufRead as _, BufReader, Read as _, Write as _},
  net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
  sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex, PoisonError,
  },
  thread,
  time::Duration,
};

/// The most connections served at once; a phone needs one.
const CONNECTIONS: usize = 8;

/// The longest request line, which bounds what a message can hold.
const LINE_LIMIT: u64 = 256 * 1024;

/// How long a new connection has to prove that it is paired.
const HELLO_PATIENCE: Duration = Duration::from_secs(10);

/// How long a paired connection may stay quiet. The phone asks every few seconds while it is in use.
const IDLE_PATIENCE: Duration = Duration::from_secs(120);

/// How long the application has to answer.
const ANSWER_PATIENCE: Duration = Duration::from_secs(20);

/// The pause after a wrong secret, so that guessing is slow.
const REFUSAL_PAUSE: Duration = Duration::from_secs(1);

/// Takes the calls to the application.
type Handler = Arc<dyn Fn(Call) + Send + Sync>;

/// The sockets being served, so that stopping can close them.
type Open = Arc<Mutex<HashMap<u64, TcpStream>>>;

/// A running server. Dropping it stops listening and closes every connection.
pub struct Server {
  address: SocketAddr,
  stopped: Arc<AtomicBool>,
  open: Open,
  accepting: Option<thread::JoinHandle<()>>,
}

// Starting.
impl Server {
  /// Listens on the identity's port and hands every request of a paired phone to `handler`. `name` is what the phone calls this
  /// computer.
  pub fn start(identity: &Identity, name: String, handler: impl Fn(Call) + Send + Sync + 'static) -> io::Result<Self> {
    let config = Arc::new(tls(identity)?);
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, identity.port))?;
    let address = listener.local_addr()?;
    let stopped = Arc::new(AtomicBool::new(false));
    let open = Open::default();
    let shared = Shared { config, token: identity.token.clone(), name, handler: Arc::new(handler), open: open.clone() };
    let stopping = stopped.clone();
    let accepting = thread::Builder::new().name("remote-accept".into()).spawn(move || shared.accept(listener, &stopping))?;
    Ok(Self { address, stopped, open, accepting: Some(accepting) })
  }

  /// The port that is listened on, which differs from the identity's when that is 0.
  pub fn port(&self) -> u16 {
    self.address.port()
  }
}

// Stopping.
impl Drop for Server {
  /// Wakes the accepting thread so that it ends and frees the port, then closes what is open.
  fn drop(&mut self) {
    self.stopped.store(true, Ordering::SeqCst);
    let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.address.port()));
    if let Some(accepting) = self.accepting.take() {
      let _ = accepting.join();
    }
    for stream in self.open.lock().unwrap_or_else(PoisonError::into_inner).values() {
      let _ = stream.shutdown(Shutdown::Both);
    }
  }
}

/// The server side of TLS with the identity's certificate.
fn tls(identity: &Identity) -> io::Result<ServerConfig> {
  let certificate = CertificateDer::from(identity.certificate_der());
  let key = PrivateKeyDer::from(PrivatePkcs8KeyDer::from(identity.key_der()));
  ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
    .with_safe_default_protocol_versions()
    .map_err(io::Error::other)?
    .with_no_client_auth()
    .with_single_cert(vec![certificate], key)
    .map_err(io::Error::other)
}

/// What every connection needs.
#[derive(Clone)]
struct Shared {
  config: Arc<ServerConfig>,
  token: String,
  name: String,
  handler: Handler,
  open: Open,
}

// Serving.
impl Shared {
  /// Takes connections until the server stops.
  fn accept(self, listener: TcpListener, stopped: &AtomicBool) {
    for (number, stream) in (0u64..).zip(listener.incoming()) {
      if stopped.load(Ordering::SeqCst) {
        break;
      }
      let Ok(stream) = stream else { continue };
      let Ok(handle) = stream.try_clone() else { continue };
      {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        // Refused by closing: the stream is dropped here.
        if open.len() >= CONNECTIONS {
          continue;
        }
        open.insert(number, handle);
      }
      let shared = self.clone();
      let spawned = thread::Builder::new().name("remote-connection".into()).spawn(move || {
        // A connection that breaks is the phone leaving, which needs no report.
        let _ = shared.serve(stream);
        shared.open.lock().unwrap_or_else(PoisonError::into_inner).remove(&number);
      });
      if spawned.is_err() {
        self.open.lock().unwrap_or_else(PoisonError::into_inner).remove(&number);
      }
    }
  }

  /// Answers one connection until it closes, goes quiet or misbehaves.
  fn serve(&self, stream: TcpStream) -> io::Result<()> {
    stream.set_read_timeout(Some(HELLO_PATIENCE))?;
    stream.set_write_timeout(Some(HELLO_PATIENCE))?;
    stream.set_nodelay(true)?;
    let session = ServerConnection::new(self.config.clone()).map_err(io::Error::other)?;
    let mut lines = BufReader::new(StreamOwned::new(session, stream));
    let mut paired = false;
    loop {
      let mut line = String::new();
      if (&mut lines).take(LINE_LIMIT).read_line(&mut line)? == 0 || !line.ends_with('\n') {
        return Ok(());
      }
      let Ok(request) = serde_json::from_str::<Map<String, Value>>(&line) else { return Ok(()) };
      let id = request.get("id").cloned().unwrap_or(Value::Null);
      let answer = if paired {
        self.answer(id, request)
      } else if !self.is_paired(&request) {
        thread::sleep(REFUSAL_PAUSE);
        let refusal = json!({ "id": id, "error": "This phone is not paired.", "code": "unpaired" });
        send(lines.get_mut(), &refusal)?;
        return Ok(());
      } else if !is_supported(&request) {
        // Closed right away, so that nothing the phone sends afterwards is acted on. The secret is checked first: only a paired
        // phone learns anything about this computer.
        let refusal = json!({ "id": id, "error": "Update the app on your phone to use it with this computer.", "code": "incompatible" });
        send(lines.get_mut(), &refusal)?;
        return Ok(());
      } else {
        paired = true;
        lines.get_ref().sock.set_read_timeout(Some(IDLE_PATIENCE))?;
        json!({ "id": id, "ok": { "version": PROTOCOL_VERSION, "name": self.name, "capabilities": CAPABILITIES } })
      };
      send(lines.get_mut(), &answer)?;
    }
  }

  /// Whether the first request carries the secret. The hashes are compared, so that the time taken tells nothing.
  fn is_paired(&self, request: &Map<String, Value>) -> bool {
    let hello = request.get("method").and_then(Value::as_str) == Some("hello");
    let offered = request.get("token").and_then(Value::as_str).unwrap_or_default();
    let hash = |text: &str| digest::digest(&digest::SHA256, text.as_bytes());
    hello && hash(offered).as_ref() == hash(&self.token).as_ref()
  }

  /// Asks the application. An answer equal to the one the phone already has (`known`) is told in a few bytes.
  fn answer(&self, id: Value, mut request: Map<String, Value>) -> Value {
    let known = request.remove("known");
    request.remove("id");
    let Ok(method) = serde_json::from_value::<Method>(Value::Object(request)) else {
      return json!({ "id": id, "error": "The request is not understood. Update the apps." });
    };
    let (reply, answered) = mpsc::channel();
    (self.handler)(Call { method, reply });
    match answered.recv_timeout(ANSWER_PATIENCE) {
      Ok(Ok(value)) => {
        let revision = fingerprint(&value.to_string());
        if known.as_ref().and_then(Value::as_str) == Some(revision.as_str()) {
          json!({ "id": id, "unchanged": true })
        } else {
          json!({ "id": id, "ok": value, "revision": revision })
        }
      }
      Ok(Err(error)) => json!({ "id": id, "error": error }),
      Err(_) => json!({ "id": id, "error": "The computer did not answer in time." }),
    }
  }
}

/// Whether the phone of this `hello` can still be served. A newer phone is let in and decides for itself from the answer.
fn is_supported(hello: &Map<String, Value>) -> bool {
  // Phones from before the version was sent speak version 1.
  let version = hello.get("version").map_or(Some(1), Value::as_u64);
  version.is_some_and(|version| version >= u64::from(OLDEST_PHONE_VERSION))
}

/// Writes one answer line.
fn send(stream: &mut StreamOwned<ServerConnection, TcpStream>, answer: &Value) -> io::Result<()> {
  let mut line = answer.to_string();
  line.push('\n');
  stream.write_all(line.as_bytes())?;
  stream.flush()
}
