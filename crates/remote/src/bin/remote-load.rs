//! A stand-in computer for measuring the mobile app under load (`docs/mobile-performance.md`). It serves made-up conversations over
//! the real server and protocol, behind a relay that counts the bytes on the network and can cut it. It prints its pairing link and
//! runs until it is stopped.

use serde_json::{json, Value};
use std::{
  io::{self, Read as _, Write as _},
  net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
  path::PathBuf,
  sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex, PoisonError,
  },
  thread,
  time::{Duration, SystemTime, UNIX_EPOCH},
};
use ws_remote::{local_hosts, pairing_link, Call, Identity, Method, Server};

/// The entries of each transcript, the most the desktop app sends.
const ITEMS: usize = 150;

/// The conversations in the list, the most the desktop app sends.
const THREADS: usize = 200;

/// The words of one streamed reply, after which it starts again.
const REPLY_WORDS: u128 = 600;

/// The time between two words of a streamed reply.
const WORD_MILLISECONDS: u128 = 50;

/// How often a watching phone is told that the conversation changed.
const TICK: Duration = Duration::from_millis(WORD_MILLISECONDS as u64);

/// The characters of output of the busy tool step, the most the desktop app sends.
const OUTPUT: usize = 1_500;

/// What the command line asks for.
struct Options {
  /// The port the phone connects to.
  port: u16,
  /// Whether only this machine is named in the pairing link.
  loopback: bool,
  /// The file that is kept up to date with the bytes relayed, as `down up`.
  stats: Option<PathBuf>,
  /// How often every connection is cut, to measure reconnecting.
  cut: Option<Duration>,
}

// Reading them.
impl Options {
  /// Reads the arguments; `None` when one is not understood.
  fn read(mut arguments: impl Iterator<Item = String>) -> Option<Self> {
    let mut options = Self { port: 47831, loopback: false, stats: None, cut: None };
    while let Some(argument) = arguments.next() {
      match argument.as_str() {
        "--loopback" => options.loopback = true,
        "--port" => options.port = arguments.next()?.parse().ok()?,
        "--stats" => options.stats = Some(arguments.next()?.into()),
        "--cut-every" => options.cut = Some(Duration::from_secs(arguments.next()?.parse().ok().filter(|seconds| *seconds > 0)?)),
        _ => return None,
      }
    }
    Some(options)
  }
}

/// The bytes that crossed the relay, TLS included.
#[derive(Default)]
struct Traffic {
  /// From the computer to the phone.
  down: AtomicU64,
  /// From the phone to the computer.
  up: AtomicU64,
}

/// The connections being relayed, so that they can be cut.
type Open = Arc<Mutex<Vec<TcpStream>>>;

/// Milliseconds since 1970.
fn now() -> u128 {
  SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis())
}

/// The reply as far as it has arrived at this time. Each word is the time it was written, so that the reader can tell its delay.
fn writing(time: u128) -> String {
  let latest = time / WORD_MILLISECONDS;
  let first = latest - latest % REPLY_WORDS;
  (first..=latest).map(|word| format!("t{} ", word * WORD_MILLISECONDS)).collect()
}

/// One entry of a transcript, of the kinds in the proportion a working conversation has them.
fn item(position: usize) -> Value {
  let paragraph = "The change keeps the **order** of the entries and reads `position` once. ".repeat(6);
  match position % 5 {
    0 => json!({ "kind": "user", "position": position, "text": "Please look at this once more." }),
    1 => json!({ "kind": "thought", "position": position, "text": paragraph }),
    2 => json!({ "kind": "tool", "position": position, "name": "Bash", "summary": "cargo test", "output": "ok\n".repeat(200) }),
    _ => json!({ "kind": "reply", "position": position, "text": format!("{paragraph}\n\n```rust\nlet total = items.len();\n```\n") }),
  }
}

/// One line of the list of conversations.
fn summary(id: &str, working: bool) -> Value {
  json!({
    "id": id, "title": format!("Load: {id}"), "project": "load", "assistant": "load", "status": if working { "working" } else { "open" },
    "updated": 0, "waiting": 0, "unseen": false, "pinned": false,
  })
}

/// A conversation: `long` is idle, `stream` has a reply being written and `output` a tool step whose output keeps changing.
fn thread_value(id: &str, time: u128) -> Value {
  let mut items: Vec<Value> = (0..ITEMS).map(item).collect();
  if id == "output" {
    let line = format!("{time} compiling a crate of the workspace\n");
    let output: String = line.chars().cycle().take(OUTPUT).collect();
    items[ITEMS - 1] = json!({ "kind": "tool", "position": ITEMS - 1, "name": "Bash", "summary": "cargo build", "output": output });
  }
  let working = id != "long";
  json!({
    "summary": summary(id, working), "items": items, "earlier": 0, "writing": if id == "stream" { writing(time) } else { String::new() },
    "queued": [], "requests": [], "working": working, "branch": "main", "changes": [],
  })
}

/// Answers a request of the phone and, for a watch of a working conversation, keeps saying that it changed.
fn answer(call: Call) {
  let value = match &call.method {
    Method::Overview => {
      let threads: Vec<Value> = ["long", "stream", "output"]
        .into_iter()
        .map(|id| summary(id, id != "long"))
        .chain((3..THREADS).map(|number| summary(&format!("idle-{number}"), false)))
        .collect();
      Ok(json!({ "projects": [], "threads": threads }))
    }
    Method::Thread { thread } | Method::Watch { thread } => Ok(thread_value(thread, now())),
    _ => Err("The load computer only serves what is read.".to_string()),
  };
  if let (Method::Watch { thread }, Some(signal)) = (&call.method, call.changes) {
    // An idle conversation keeps its signal too, since dropping it would end the subscription.
    let busy = thread != "long";
    thread::spawn(move || {
      let alive = signal.watching();
      while alive.strong_count() > 0 {
        thread::sleep(TICK);
        if busy && !signal.raise() {
          break;
        }
      }
    });
  }
  let _ = call.reply.send(value);
}

/// Copies one direction of a relayed connection and counts it, then closes both ends.
fn pump(mut from: TcpStream, mut to: TcpStream, count: &AtomicU64) {
  let mut buffer = [0; 64 * 1024];
  while let Ok(read @ 1..) = from.read(&mut buffer) {
    // Counted before it is passed on, so that the reader never has bytes that are not counted yet.
    count.fetch_add(read as u64, Ordering::SeqCst);
    if to.write_all(&buffer[..read]).is_err() {
      break;
    }
  }
  let _ = from.shutdown(Shutdown::Both);
  let _ = to.shutdown(Shutdown::Both);
}

/// Passes one connection of the phone on to the server.
fn relay(phone: TcpStream, server: u16, traffic: &Arc<Traffic>, open: &Open) -> io::Result<()> {
  let computer = TcpStream::connect((Ipv4Addr::LOCALHOST, server))?;
  phone.set_nodelay(true)?;
  computer.set_nodelay(true)?;
  open.lock().unwrap_or_else(PoisonError::into_inner).extend([phone.try_clone()?, computer.try_clone()?]);
  let (to_phone, to_computer) = (phone.try_clone()?, computer.try_clone()?);
  let (down, up) = (traffic.clone(), traffic.clone());
  thread::spawn(move || pump(computer, to_phone, &down.down));
  thread::spawn(move || pump(phone, to_computer, &up.up));
  Ok(())
}

/// Writes the totals whenever they changed. The file is replaced, so that a reader never sees half of it.
fn report(path: PathBuf, traffic: &Traffic) {
  let mut last = None;
  loop {
    let totals = (traffic.down.load(Ordering::SeqCst), traffic.up.load(Ordering::SeqCst));
    if last != Some(totals) {
      let part = path.with_extension("part");
      if std::fs::write(&part, format!("{} {}\n", totals.0, totals.1)).and_then(|()| std::fs::rename(&part, &path)).is_ok() {
        last = Some(totals);
      }
    }
    thread::sleep(Duration::from_millis(20));
  }
}

/// Starts the server and the relay before it, prints the link and relays until the process is stopped.
fn main() -> io::Result<()> {
  let Some(options) = Options::read(std::env::args().skip(1)) else {
    eprintln!("Usage: remote-load [--loopback] [--port PORT] [--stats FILE] [--cut-every SECONDS]");
    std::process::exit(2);
  };
  // The server takes a free port of its own; the link names the relay's.
  let mut identity = Identity::generate(0)?;
  let server = Server::start(&identity, "Load".into(), answer)?;
  let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, options.port))?;
  identity.port = listener.local_addr()?.port();
  let hosts = if options.loopback { vec![Ipv4Addr::LOCALHOST.to_string()] } else { local_hosts() };
  println!("{}", pairing_link(&identity, &hosts));

  let traffic = Arc::new(Traffic::default());
  let open = Open::default();
  if let Some(path) = options.stats {
    let traffic = traffic.clone();
    thread::spawn(move || report(path, &traffic));
  }
  if let Some(pause) = options.cut {
    let open = open.clone();
    thread::spawn(move || loop {
      thread::sleep(pause);
      for stream in open.lock().unwrap_or_else(PoisonError::into_inner).drain(..) {
        let _ = stream.shutdown(Shutdown::Both);
      }
    });
  }
  for phone in listener.incoming() {
    // A connection that cannot be passed on is closed, which the phone meets as a computer that left.
    let _ = phone.and_then(|phone| relay(phone, server.port(), &traffic, &open));
  }
  Ok(())
}
