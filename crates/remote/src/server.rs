//! Listens for paired phones. Each connection has a thread of its own that reads a request, waits for the application's answer and
//! writes it, so there is never more than one request per connection in flight. A connection that watches a conversation or a terminal is
//! written to from then on: its thread sleeps until the application signals a change, so a quiet conversation costs a ping.

use crate::{
  change, find, review::fingerprint, Call, Cancel, Identity, Method, Previews, Signal, CAPABILITIES, OLDEST_PHONE_VERSION, PROTOCOL_VERSION,
};
use ring::digest;
use rustls::{
  pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
  ServerConfig, ServerConnection, StreamOwned,
};
use serde_json::{json, Map, Value};
use std::{
  collections::{HashMap, VecDeque},
  io::{self, BufRead as _, BufReader, Read as _, Write as _},
  net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
  path::Path,
  sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, RecvTimeoutError},
    Arc, Mutex, PoisonError,
  },
  thread,
  time::{Duration, Instant},
};

/// The most connections served at once besides tunnels; a phone needs one, and a second while it watches a conversation.
const CONNECTIONS: usize = 8;

/// The most watching connections. A phone that lost the network leaves one behind that is not yet known to be dead, so the oldest
/// gives way to a new one, which keeps room for requests.
const WATCHERS: usize = 4;

/// How long a watching connection stays silent before it says that it is still there. The phone gives up after a few of these.
const PING_PAUSE: Duration = Duration::from_secs(15);

/// The shortest time between two changes, so that a reply arriving word by word is sent in small batches.
const CHANGE_PAUSE: Duration = Duration::from_millis(100);

/// The longest first line, which bounds what a phone that has not proven anything can make the computer hold.
const LINE_LIMIT: u64 = 256 * 1024;

/// The longest line of a paired phone, which can carry a picture.
const PAIRED_LINE_LIMIT: u64 = 4 * 1024 * 1024;

/// How long a new connection has to prove that it is paired.
const HELLO_PATIENCE: Duration = Duration::from_secs(10);

/// How long a paired connection may stay quiet. The phone asks every few seconds while it is in use.
const IDLE_PATIENCE: Duration = Duration::from_secs(120);

/// How long the application has to answer.
const ANSWER_PATIENCE: Duration = Duration::from_secs(20);

/// How often a waiting request looks whether the phone is still there.
const LEFT_PAUSE: Duration = Duration::from_millis(100);

/// What is said when the application does not answer.
const TOO_LATE: &str = "The computer did not answer in time.";

/// The pause after a wrong secret, so that guessing is slow.
const REFUSAL_PAUSE: Duration = Duration::from_secs(1);

/// Takes the calls to the application.
type Handler = Arc<dyn Fn(Call) + Send + Sync>;

/// The sockets being served, so that stopping can close them.
type Open = Arc<Mutex<HashMap<u64, TcpStream>>>;

/// The numbers of the watching connections, oldest first.
type Watching = Arc<Mutex<VecDeque<u64>>>;

/// A running server. Dropping it stops listening and closes every connection.
pub struct Server {
  address: SocketAddr,
  stopped: Arc<AtomicBool>,
  open: Open,
  previews: Previews,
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
    let previews = Previews::default();
    let shared = Shared {
      config,
      token: identity.token.clone(),
      name,
      handler: Arc::new(handler),
      open: open.clone(),
      watching: Watching::default(),
      previews: previews.clone(),
    };
    let stopping = stopped.clone();
    let accepting = thread::Builder::new().name("remote-accept".into()).spawn(move || shared.accept(listener, &stopping))?;
    Ok(Self { address, stopped, open, previews, accepting: Some(accepting) })
  }

  /// The port that is listened on, which differs from the identity's when that is 0.
  pub fn port(&self) -> u16 {
    self.address.port()
  }

  /// The development servers shared with paired phones. Nothing is shared at the start, and stopping the server ends every share.
  pub fn previews(&self) -> &Previews {
    &self.previews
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
    self.previews.clear();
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
  watching: Watching,
  previews: Previews,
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
        if open.len() >= CONNECTIONS + self.previews.tunnels() {
          continue;
        }
        open.insert(number, handle);
      }
      let shared = self.clone();
      let spawned = thread::Builder::new().name("remote-connection".into()).spawn(move || {
        // A connection that breaks is the phone leaving, which needs no report.
        let _ = shared.serve(number, stream);
        shared.watching.lock().unwrap_or_else(PoisonError::into_inner).retain(|watching| *watching != number);
        shared.open.lock().unwrap_or_else(PoisonError::into_inner).remove(&number);
      });
      if spawned.is_err() {
        self.open.lock().unwrap_or_else(PoisonError::into_inner).remove(&number);
      }
    }
  }

  /// Answers one connection until it closes, goes quiet or misbehaves.
  fn serve(&self, number: u64, stream: TcpStream) -> io::Result<()> {
    stream.set_read_timeout(Some(HELLO_PATIENCE))?;
    stream.set_write_timeout(Some(HELLO_PATIENCE))?;
    stream.set_nodelay(true)?;
    let session = ServerConnection::new(self.config.clone()).map_err(io::Error::other)?;
    let mut lines = BufReader::new(StreamOwned::new(session, stream));
    let mut paired = false;
    loop {
      let mut line = String::new();
      let limit = if paired { PAIRED_LINE_LIMIT } else { LINE_LIMIT };
      if (&mut lines).take(limit).read_line(&mut line)? == 0 || !line.ends_with('\n') {
        return Ok(());
      }
      let Ok(request) = serde_json::from_str::<Map<String, Value>>(&line) else { return Ok(()) };
      let id = request.get("id").cloned().unwrap_or(Value::Null);
      let answer = if paired && matches!(request.get("method").and_then(Value::as_str), Some("watch" | "console")) {
        // The rest of the connection belongs to the watch.
        return self.watch(number, lines.get_mut(), id, request);
      } else if paired && request.get("method").and_then(Value::as_str) == Some("search") {
        // The rest of the connection belongs to the search, so that closing it is what cancels.
        return self.search(lines.get_mut(), id, request);
      } else if paired && request.get("method").and_then(Value::as_str) == Some("tunnel") {
        // The rest of the connection is bytes to and from the shared server.
        return self.tunnel(lines, id, request);
      } else if paired {
        self.answer(id, request, &lines.get_ref().sock)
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

  /// Answers one request. An answer equal to the one the phone already has (`known`) is told in a few bytes.
  fn answer(&self, id: Value, mut request: Map<String, Value>, socket: &TcpStream) -> Value {
    let known = request.remove("known");
    request.remove("id");
    let Ok(method) = serde_json::from_value::<Method>(Value::Object(request)) else { return not_understood(id) };
    // The shares are the server's own, so the list needs no window.
    let answer = match method {
      Method::Previews => Ok(self.previews.list()),
      // A language server can take long, and a phone that stops waiting closes the connection, which ends the work.
      Method::Language { .. } => self.ask_while_wanted(method, socket),
      method => self.ask(method, None),
    };
    match answer {
      Ok(value) => {
        let revision = revision(&value);
        current(id, value, &revision, known.as_ref())
      }
      Err(error) => json!({ "id": id, "error": error }),
    }
  }

  /// Connects to a shared server and passes bytes both ways until either end closes or the share is revoked.
  fn tunnel(&self, mut lines: BufReader<StreamOwned<ServerConnection, TcpStream>>, id: Value, mut request: Map<String, Value>) -> io::Result<()> {
    request.remove("id");
    let Ok(Method::Tunnel { port }) = serde_json::from_value::<Method>(Value::Object(request)) else {
      return send(lines.get_mut(), &not_understood(id));
    };
    let pipe = match self.previews.open(port, &lines.get_ref().sock) {
      Ok(pipe) => pipe,
      Err(error) => return send(lines.get_mut(), &json!({ "id": id, "error": error })),
    };
    send(lines.get_mut(), &json!({ "id": id, "ok": {} }))?;
    // Anything that arrived with the request belongs to the shared server.
    let early = lines.buffer().to_vec();
    pipe.run(lines.into_inner(), &early)
  }

  /// Asks the application and waits for it.
  fn ask(&self, method: Method, changes: Option<Signal>) -> Result<Value, String> {
    let (reply, answered) = mpsc::channel();
    (self.handler)(Call { method, reply, changes, cancel: Cancel::default() });
    answered.recv_timeout(ANSWER_PATIENCE).unwrap_or_else(|_| Err(TOO_LATE.to_string()))
  }

  /// Asks the application and waits while the phone does; when it closes the connection, the work is told to stop.
  fn ask_while_wanted(&self, method: Method, socket: &TcpStream) -> Result<Value, String> {
    let (reply, answered) = mpsc::channel();
    let cancel = Cancel::default();
    (self.handler)(Call { method, reply, changes: None, cancel: cancel.clone() });
    let until = Instant::now() + ANSWER_PATIENCE;
    while Instant::now() < until {
      match answered.recv_timeout(LEFT_PAUSE) {
        Ok(answer) => return answer,
        Err(RecvTimeoutError::Timeout) if !left(socket).unwrap_or(true) => {}
        Err(_) => break,
      }
    }
    cancel.set();
    Err(TOO_LATE.to_string())
  }

  /// Sends a conversation or a terminal and then what changes in it, until the phone leaves or it cannot be followed.
  ///
  /// Each change names the revision it starts `from` and the `cursor` it leads to. A phone that reconnects names its cursor as
  /// `known` and is sent the whole conversation only when it has changed since. Nothing is kept for a phone that is away, and
  /// nothing queues up for a slow one: a change is worked out when it can be written.
  fn watch(&self, number: u64, stream: &mut StreamOwned<ServerConnection, TcpStream>, id: Value, mut request: Map<String, Value>) -> io::Result<()> {
    let known = request.remove("known");
    request.remove("id");
    // What is asked for again when it changes; a conversation is read without saying that it is watched.
    let (first, again) = match serde_json::from_value::<Method>(Value::Object(request)) {
      Ok(Method::Watch { thread }) => (Method::Watch { thread: thread.clone() }, Method::Thread { thread }),
      Ok(console @ Method::Console { .. }) => (console.clone(), console),
      _ => return send(stream, &not_understood(id)),
    };
    self.make_room(number);
    // The signal is in place before the conversation is read, so no change falls between the two.
    let (signal, changes, _watching) = Signal::channel();
    let mut seen = match self.ask(first, Some(signal)) {
      Ok(value) => value,
      Err(error) => return send(stream, &json!({ "id": id, "error": error })),
    };
    let mut cursor = revision(&seen);
    send(stream, &current(id.clone(), seen.clone(), &cursor, known.as_ref()))?;
    loop {
      let raised = match changes.recv_timeout(PING_PAUSE) {
        Ok(()) => true,
        Err(RecvTimeoutError::Timeout) => false,
        // The application stopped observing, so the phone has to subscribe again.
        Err(RecvTimeoutError::Disconnected) => return Ok(()),
      };
      if left(&stream.sock)? {
        return Ok(());
      }
      if !raised {
        send(stream, &json!({ "id": id, "ping": true }))?;
        continue;
      }
      let next = match self.ask(again.clone(), None) {
        Ok(value) => value,
        Err(error) => return send(stream, &json!({ "id": id, "error": error })),
      };
      // A signal for something the phone is not shown sends nothing.
      if let Some(mut change) = change::between(&seen, &next) {
        let new = revision(&next);
        change.insert("from".into(), cursor.into());
        change.insert("cursor".into(), new.clone().into());
        send(stream, &json!({ "id": id, "change": change }))?;
        (seen, cursor) = (next, new);
      }
      thread::sleep(CHANGE_PAUSE);
    }
  }

  /// Asks the application which folder the place means, then sends what is found there.
  fn search(&self, stream: &mut StreamOwned<ServerConnection, TcpStream>, id: Value, mut request: Map<String, Value>) -> io::Result<()> {
    request.remove("id");
    let Ok(method) = serde_json::from_value::<Method>(Value::Object(request)) else { return send(stream, &not_understood(id)) };
    let Method::Search { query, .. } = &method else { return send(stream, &not_understood(id)) };
    let query = query.clone();
    match self.ask(method, None) {
      Ok(place) => find::stream(stream, &id, Path::new(place["root"].as_str().unwrap_or_default()), &query),
      Err(error) => send(stream, &json!({ "id": id, "error": error })),
    }
  }

  /// Takes a place among the watching connections, closing the oldest when all are taken.
  fn make_room(&self, number: u64) {
    let mut watching = self.watching.lock().unwrap_or_else(PoisonError::into_inner);
    watching.push_back(number);
    while watching.len() > WATCHERS {
      let Some(oldest) = watching.pop_front() else { break };
      if let Some(stream) = self.open.lock().unwrap_or_else(PoisonError::into_inner).get(&oldest) {
        let _ = stream.shutdown(Shutdown::Both);
      }
    }
  }
}

/// The name of a state of an answer, equal for equal content.
fn revision(value: &Value) -> String {
  fingerprint(&value.to_string())
}

/// The answer that carries a value of this revision, or says that the phone has it.
fn current(id: Value, value: Value, revision: &str, known: Option<&Value>) -> Value {
  if known.and_then(Value::as_str) == Some(revision) {
    json!({ "id": id, "unchanged": true })
  } else {
    json!({ "id": id, "ok": value, "revision": revision })
  }
}

/// The answer to a request this version does not have.
fn not_understood(id: Value) -> Value {
  json!({ "id": id, "error": "The request is not understood. Update the apps." })
}

/// Whether a watching phone closed its end. It sends nothing while it watches, so anything to read, the end included, means so.
pub(crate) fn left(socket: &TcpStream) -> io::Result<bool> {
  socket.set_nonblocking(true)?;
  let looked = socket.peek(&mut [0]);
  socket.set_nonblocking(false)?;
  Ok(!matches!(looked, Err(error) if error.kind() == io::ErrorKind::WouldBlock))
}

/// Whether the phone of this `hello` can still be served. A newer phone is let in and decides for itself from the answer.
fn is_supported(hello: &Map<String, Value>) -> bool {
  // Phones from before the version was sent speak version 1.
  let version = hello.get("version").map_or(Some(1), Value::as_u64);
  version.is_some_and(|version| version >= u64::from(OLDEST_PHONE_VERSION))
}

/// Writes one answer line.
pub(crate) fn send(stream: &mut StreamOwned<ServerConnection, TcpStream>, answer: &Value) -> io::Result<()> {
  let mut line = answer.to_string();
  line.push('\n');
  stream.write_all(line.as_bytes())?;
  stream.flush()
}
