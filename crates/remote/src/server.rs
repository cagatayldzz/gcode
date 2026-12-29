//! Listens for paired phones. Each connection has a thread of its own that reads requests and writes answers; every request is
//! worked on by a thread of its own, so that a slow one holds up none of the others, and at most `IN_FLIGHT` at a time. A
//! connection that watches a conversation or a terminal is written to from then on: its thread sleeps until the application signals
//! a change, so a quiet conversation costs a ping.

use crate::{
  change, find,
  identity::hex,
  operations::{Ledger, Outcome},
  review::fingerprint,
  Call, Cancel, Identity, Method, Previews, Signal, CAPABILITIES, FEATURES, OLDEST_PHONE_VERSION, PROTOCOL_VERSION,
};
use ring::{
  digest,
  rand::{SecureRandom as _, SystemRandom},
};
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
    mpsc::{self, Receiver, RecvTimeoutError},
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

/// How often a waiting request looks whether it is still wanted.
const LEFT_PAUSE: Duration = Duration::from_millis(100);

/// The most requests of one connection worked on at once; further ones wait to be read. A phone keeps below it.
const IN_FLIGHT: usize = 12;

/// While requests are worked on, how long the connection waits for an answer before it looks for another request: briefly at
/// first, then longer, so that a slow request costs little. An answer itself ends the wait at once.
const QUICK_POLL: Duration = Duration::from_millis(2);

/// The wait between looks once a request has taken longer.
const SLOW_POLL: Duration = Duration::from_millis(20);

/// How long the quick looks go on after the last request or answer.
const QUICK_FOR: Duration = Duration::from_millis(100);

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
      ledger: Arc::new(Ledger::default()),
      ledger_name: random_name()?,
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

/// A name no other run of a server has.
fn random_name() -> io::Result<String> {
  let mut bytes = [0; 12];
  SystemRandom::new().fill(&mut bytes).map_err(|_| io::Error::other("no random numbers"))?;
  Ok(hex(&bytes))
}

/// The requests of one connection that are being worked on. Leaving the connection tells them that nobody waits.
#[derive(Default)]
struct Flight(Vec<(u64, Value, Cancel)>);

// Ending the work with the connection.
impl Drop for Flight {
  /// Gives up the work that can be given up.
  fn drop(&mut self) {
    self.0.iter().for_each(|(_, _, cancel)| cancel.set());
  }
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
  /// The operations phones asked for, and the name under which this run remembers them.
  ledger: Arc<Ledger>,
  ledger_name: String,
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
    if !self.greet(&mut lines)? {
      return Ok(());
    }
    let (finished, answers) = mpsc::channel::<(u64, Value)>();
    let mut flight = Flight::default();
    let mut line = Vec::new();
    let mut started = 0u64;
    let mut active = Instant::now();
    lines.get_ref().sock.set_read_timeout(Some(IDLE_PATIENCE))?;
    loop {
      while let Ok((done, answer)) = answers.try_recv() {
        flight.0.retain(|(request, ..)| *request != done);
        send(lines.get_mut(), &answer)?;
        active = Instant::now();
      }
      // With nothing being worked on, only the phone can be next, and the read waits for it. Otherwise it only takes what has
      // arrived, and the wait is for an answer.
      let waiting = !flight.0.is_empty();
      // A line that has only partly arrived stays in `line` and is read on from there.
      let room = PAIRED_LINE_LIMIT.saturating_sub(line.len() as u64);
      let read = if flight.0.len() >= IN_FLIGHT {
        // Nothing more is read until there is room, which leaves the rest with the phone.
        Err(io::Error::from(io::ErrorKind::WouldBlock))
      } else {
        lines.get_ref().sock.set_nonblocking(waiting)?;
        let read = (&mut lines).take(room).read_until(b'\n', &mut line);
        lines.get_ref().sock.set_nonblocking(false)?;
        read
      };
      match read {
        Ok(_) if line.ends_with(b"\n") => {}
        Ok(_) => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock && waiting => {
          let poll = if active.elapsed() < QUICK_FOR { QUICK_POLL } else { SLOW_POLL };
          if let Ok((done, answer)) = answers.recv_timeout(poll) {
            flight.0.retain(|(request, ..)| *request != done);
            send(lines.get_mut(), &answer)?;
            active = Instant::now();
          }
          continue;
        }
        Err(error) => return Err(error),
      }
      active = Instant::now();
      let Ok(mut request) = serde_json::from_slice::<Map<String, Value>>(&line) else { return Ok(()) };
      line.clear();
      let id = request.get("id").cloned().unwrap_or(Value::Null);
      let method = request.get("method").and_then(Value::as_str);
      if matches!(method, Some("watch" | "console" | "search" | "tunnel")) {
        // The rest of the connection belongs to it, which a phone only asks of a connection that waits for nothing.
        if !flight.0.is_empty() {
          return Ok(());
        }
        return match method {
          Some("search") => self.search(lines.get_mut(), id, request),
          Some("tunnel") => self.tunnel(lines, id, request),
          _ => self.watch(number, lines.get_mut(), id, request),
        };
      }
      if method == Some("cancel") {
        // The request is still answered, which is what frees its place on both ends.
        let cancelled = request.get("request");
        flight.0.iter().filter(|(_, id, _)| Some(id) == cancelled).for_each(|(_, _, cancel)| cancel.set());
        continue;
      }
      request.remove("id");
      started += 1;
      let cancel = Cancel::default();
      let (shared, finished, given, kept) = (self.clone(), finished.clone(), cancel.clone(), id.clone());
      let number = started;
      let spawned = thread::Builder::new().name("remote-request".into()).spawn(move || {
        // The connection may be gone, which leaves nobody to tell.
        let _ = finished.send((number, shared.answer(kept, request, &given)));
      });
      match spawned {
        Ok(_) => flight.0.push((started, id, cancel)),
        Err(_) => send(lines.get_mut(), &json!({ "id": id, "error": TOO_LATE }))?,
      }
    }
  }

  /// Reads the first line and answers it. False ends the connection: the phone is not paired or cannot be served.
  fn greet(&self, lines: &mut BufReader<StreamOwned<ServerConnection, TcpStream>>) -> io::Result<bool> {
    let mut line = String::new();
    if (&mut *lines).take(LINE_LIMIT).read_line(&mut line)? == 0 || !line.ends_with('\n') {
      return Ok(false);
    }
    let Ok(request) = serde_json::from_str::<Map<String, Value>>(&line) else { return Ok(false) };
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    if !self.is_paired(&request) {
      thread::sleep(REFUSAL_PAUSE);
      let refusal = json!({ "id": id, "error": "This phone is not paired.", "code": "unpaired" });
      send(lines.get_mut(), &refusal)?;
      return Ok(false);
    }
    if !is_supported(&request) {
      // Closed right away, so that nothing the phone sends afterwards is acted on. The secret is checked first: only a paired
      // phone learns anything about this computer.
      let refusal = json!({ "id": id, "error": "Update the app on your phone to use it with this computer.", "code": "incompatible" });
      send(lines.get_mut(), &refusal)?;
      return Ok(false);
    }
    let capabilities: Vec<&str> = CAPABILITIES.iter().chain(FEATURES).copied().collect();
    let host = json!({ "version": PROTOCOL_VERSION, "name": self.name, "capabilities": capabilities, "ledger": self.ledger_name });
    send(lines.get_mut(), &json!({ "id": id, "ok": host }))?;
    Ok(true)
  }

  /// Whether the first request carries the secret. The hashes are compared, so that the time taken tells nothing.
  fn is_paired(&self, request: &Map<String, Value>) -> bool {
    let hello = request.get("method").and_then(Value::as_str) == Some("hello");
    let offered = request.get("token").and_then(Value::as_str).unwrap_or_default();
    let hash = |text: &str| digest::digest(&digest::SHA256, text.as_bytes());
    hello && hash(offered).as_ref() == hash(&self.token).as_ref()
  }

  /// Answers one request. An answer equal to the one the phone already has (`known`) is told in a few bytes. A request with an
  /// operation id is carried out once however often it is sent.
  fn answer(&self, id: Value, mut request: Map<String, Value>, cancel: &Cancel) -> Value {
    let known = request.remove("known");
    let operation = request.remove("operation").and_then(|operation| operation.as_str().map(str::to_string));
    let Ok(method) = serde_json::from_value::<Method>(Value::Object(request.clone())) else { return not_understood(id) };
    let answer = match (operation, method) {
      // The shares are the server's own, so the list needs no window.
      (_, Method::Previews) => Ok(self.previews.list()),
      // Not given up when the phone stops waiting: what changes something is finished, and the phone asks how it went.
      (Some(operation), method) => {
        let start = || self.start(method, None, Cancel::default());
        match self.ledger.run(&operation, &request, ANSWER_PATIENCE, start) {
          Outcome::Answered(answer) => answer,
          Outcome::Unknown => return json!({ "id": id, "error": TOO_LATE, "code": "uncertain" }),
          Outcome::Reused => return not_understood(id),
        }
      }
      // A language server can take long, and a phone that stops waiting ends the work.
      (None, method @ Method::Language { .. }) => self.ask_while_wanted(method, cancel),
      (None, method) => self.ask(method, None),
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

  /// Hands a request to the application and returns where its answer will arrive.
  fn start(&self, method: Method, changes: Option<Signal>, cancel: Cancel) -> Receiver<Result<Value, String>> {
    let (reply, answered) = mpsc::channel();
    (self.handler)(Call { method, reply, changes, cancel });
    answered
  }

  /// Asks the application and waits for it.
  fn ask(&self, method: Method, changes: Option<Signal>) -> Result<Value, String> {
    self.start(method, changes, Cancel::default()).recv_timeout(ANSWER_PATIENCE).unwrap_or_else(|_| Err(TOO_LATE.to_string()))
  }

  /// Asks the application and waits while the phone does; once it no longer does, the work is told to stop.
  fn ask_while_wanted(&self, method: Method, cancel: &Cancel) -> Result<Value, String> {
    let answered = self.start(method, None, cancel.clone());
    let until = Instant::now() + ANSWER_PATIENCE;
    while Instant::now() < until && !cancel.is_set() {
      match answered.recv_timeout(LEFT_PAUSE) {
        Ok(answer) => return answer,
        Err(RecvTimeoutError::Timeout) => {}
        Err(RecvTimeoutError::Disconnected) => break,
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
