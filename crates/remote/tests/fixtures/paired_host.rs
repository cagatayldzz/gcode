//! A double of the desktop app for the mobile app's workflow test (`scripts/ci/test-mobile.sh`): the real server, protocol and
//! encoder, with one scripted conversation in place of the windows and the assistant. The phone's requests drive the script, so
//! that each step happens when the test asks for it and not after a guessed time. It prints its pairing link and serves until it
//! is stopped. The secret and the certificate are made at the start and never written anywhere. It also serves and shares a
//! fixture page, as a development server would, and takes the screenshot the phone sends back.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use ring::digest;
use serde_json::{json, Value};
use std::{
  io::{self, Read as _, Write as _},
  net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
  sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, MutexGuard, PoisonError,
  },
  thread,
  time::Duration,
};
use ws_conversation::{Conversation, Item, Request};
use ws_remote::{pairing_link, review_of, save_picture, Call, Decision, Identity, Method, Server, Signal};

/// The one listed project, as path and name.
const PROJECT: (&str, &str) = ("/sample", "Sample");

/// The id of the conversation the phone starts.
const THREAD: &str = "thread-1";

/// How long after a request the script goes on, so that the request's own answer is on the phone first.
const STEP_PAUSE: Duration = Duration::from_millis(500);

/// How long no connection is let through after the cut.
const OUTAGE: Duration = Duration::from_secs(1);

/// The page of the fixture development server.
const PAGE: &str = include_str!("preview.html");

/// What the fixture page is sent over its WebSocket.
const LIVE: &str = "Updated over WebSocket";

/// Locks a value of the script, which stays usable after a panic elsewhere.
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
  value.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What stands between the phone and the server, so that the network can be lost in the middle of a reply.
#[derive(Default)]
struct Relay {
  /// Both ends of every connection passed on.
  open: Mutex<Vec<TcpStream>>,
  /// While set, a new connection is closed right away.
  down: AtomicBool,
}

// Passing connections on and cutting them.
impl Relay {
  /// Passes one connection of the phone on to the server.
  fn pass(&self, phone: TcpStream, server: u16) -> io::Result<()> {
    if self.down.load(Ordering::SeqCst) {
      return Ok(());
    }
    let computer = TcpStream::connect((Ipv4Addr::LOCALHOST, server))?;
    lock(&self.open).extend([phone.try_clone()?, computer.try_clone()?]);
    pump(phone.try_clone()?, computer.try_clone()?);
    pump(computer, phone);
    Ok(())
  }

  /// Closes every connection and lets none through until `restore`.
  fn cut(&self) {
    self.down.store(true, Ordering::SeqCst);
    for stream in lock(&self.open).drain(..) {
      let _ = stream.shutdown(Shutdown::Both);
    }
  }

  /// Lets connections through again.
  fn restore(&self) {
    self.down.store(false, Ordering::SeqCst);
  }
}

/// Copies one direction of a connection on a thread of its own, then closes both ends.
fn pump(mut from: TcpStream, mut to: TcpStream) {
  thread::spawn(move || {
    let _ = io::copy(&mut from, &mut to);
    let _ = from.shutdown(Shutdown::Both);
    let _ = to.shutdown(Shutdown::Both);
  });
}

/// Where the script stands.
#[derive(Default)]
struct Script {
  /// The conversation, once the phone started it.
  conversation: Option<Conversation>,
  /// The watching connections.
  watching: Vec<Signal>,
  /// Whether the reply has begun to grow.
  streamed: bool,
  /// Whether the connection was cut and the phone has not subscribed again since.
  interrupted: bool,
}

// Telling the phone.
impl Script {
  /// Says that the conversation changed and forgets the connections that are gone.
  fn changed(&mut self) {
    self.watching.retain(Signal::raise);
  }

  /// The conversation with this id.
  fn find(&mut self, thread: &str) -> Result<&mut Conversation, String> {
    self.conversation.as_mut().filter(|conversation| conversation.id == thread).ok_or_else(|| "No such conversation.".to_string())
  }
}

/// The computer the phone is paired with.
#[derive(Clone, Default)]
struct Computer {
  script: Arc<Mutex<Script>>,
  relay: Arc<Relay>,
}

// Answering the phone.
impl Computer {
  /// Runs a step of the script a little later.
  fn later(&self, step: impl FnOnce(&Self) + Send + 'static) {
    let computer = self.clone();
    thread::spawn(move || {
      thread::sleep(STEP_PAUSE);
      step(&computer);
    });
  }

  /// Answers one request.
  fn answer(&self, call: Call) {
    let answer = self.run(call.method, call.changes);
    let _ = call.reply.send(answer);
  }

  /// Does what a request asks for.
  fn run(&self, method: Method, changes: Option<Signal>) -> Result<Value, String> {
    let mut script = lock(&self.script);
    match method {
      Method::Overview => {
        let line = |conversation: &Conversation| ws_remote::summary(conversation, &conversation.title, PROJECT.1);
        let threads = script.conversation.iter().map(line).collect();
        Ok(ws_remote::overview([(PROJECT.0.to_string(), PROJECT.1.to_string())], threads))
      }
      Method::Thread { thread } => detail(script.find(&thread)?),
      Method::Watch { thread } => {
        if let Some(signal) = changes {
          script.watching.push(signal);
        }
        // Said only to a phone that came back, so that the test sees that it did.
        if std::mem::take(&mut script.interrupted) {
          script.find(&thread)?.items.push(Item::Notice { text: "Back after a lost connection.".into() });
        }
        if !std::mem::replace(&mut script.streamed, true) {
          self.later(Self::stream);
        }
        detail(script.find(&thread)?)
      }
      Method::Start { project, text } => {
        if project != PROJECT.0 {
          return Err("No such project.".into());
        }
        script.conversation = Some(started(text));
        Ok(json!({ "thread": THREAD }))
      }
      Method::Send { thread, text } => {
        script.find(&thread)?;
        if text != "continue" {
          return Err(format!("The script does not expect this message: {text}"));
        }
        self.later(Self::interrupt);
        Ok(json!({}))
      }
      Method::Input { thread, request } => {
        let review = review_of(waiting(script.find(&thread)?, &request)?);
        let input = review.input().map_err(|_| "Too long.".to_string())?;
        Ok(json!({ "input": input, "revision": review.revision() }))
      }
      Method::Answer { thread, request, decision, revision } => {
        let conversation = script.find(&thread)?;
        // The same check as the desktop app: agreeing needs the revision of the request as it is now.
        review_of(waiting(conversation, &request)?).permits(decision, revision.as_deref()).map_err(|_| "The request changed.".to_string())?;
        conversation.waiting.clear();
        if decision != Decision::Deny {
          let output = Some("Removed the build folder.".to_string());
          conversation.items.push(Item::Tool { id: "tool-1".into(), name: "Bash".into(), summary: "Clean up".into(), output, failed: false });
          conversation.writing = "Checking the result".into();
        }
        script.changed();
        Ok(json!({}))
      }
      Method::Stop { thread } => {
        let conversation = script.find(&thread)?;
        conversation.working = false;
        conversation.writing.clear();
        conversation.items.push(Item::Notice { text: "Stopped by the phone.".into() });
        script.changed();
        Ok(json!({}))
      }
      Method::Attach { thread, text, image } => {
        script.find(&thread)?;
        let folder = std::env::temp_dir().join("paired-host-pictures");
        let picture = save_picture(&folder, &image).map_err(|error| error.to_string())?;
        // Only that it arrived is kept.
        let _ = std::fs::remove_file(picture);
        script.find(&thread)?.items.push(Item::Notice { text: format!("Screenshot received: {text}") });
        script.changed();
        Ok(json!({}))
      }
      // The script asks no questions, and the workflow looks at no files.
      _ => Err("The script does not cover this.".into()),
    }
  }

  /// Adds to the reply being written.
  fn stream(&self) {
    let mut script = lock(&self.script);
    if let Some(conversation) = script.conversation.as_mut() {
      conversation.writing.push_str(" one by one");
    }
    script.changed();
  }

  /// Loses the network, finishes the reply and asks for a permission meanwhile, then lets the phone back.
  fn interrupt(&self) {
    self.relay.cut();
    {
      let mut script = lock(&self.script);
      if let Some(conversation) = script.conversation.as_mut() {
        conversation.writing.clear();
        conversation.items.push(Item::Reply { text: "Every file was read while you were away.".into(), at: conversation.updated });
        conversation.waiting.push(permission());
      }
      script.interrupted = true;
      script.changed();
    }
    thread::sleep(OUTAGE);
    self.relay.restore();
  }
}

/// Everything the phone shows of the conversation.
fn detail(conversation: &Conversation) -> Result<Value, String> {
  Ok(ws_remote::detail(conversation, &conversation.title, &[], PROJECT.1))
}

/// The waiting request with this id.
fn waiting<'a>(conversation: &'a Conversation, id: &str) -> Result<&'a Request, String> {
  conversation.waiting.iter().find(|request| request.id == id).ok_or_else(|| "Already answered.".to_string())
}

/// The conversation as it is right after the phone started it.
fn started(text: String) -> Conversation {
  let mut conversation = Conversation::new(PROJECT.0.into(), PROJECT.0.into(), "assistant");
  conversation.id = THREAD.into();
  conversation.title.clone_from(&text);
  conversation.items.push(Item::User { text, at: conversation.updated });
  conversation.writing = "Reading the files".into();
  conversation.working = true;
  conversation
}

/// A permission request whose input is too long to be sent whole, so that the phone has to ask for it before it can agree.
fn permission() -> Request {
  let command = format!("rm -rf build {}# end-of-command", "cache ".repeat(260));
  Request {
    id: "permission-1".into(),
    tool: "Bash".into(),
    summary: "Clean up".into(),
    input: json!({ "command": command }),
    suggestions: Value::Null,
  }
}

/// Serves the fixture page, and on `/live` a WebSocket that says one thing and stays open.
fn fixture() -> io::Result<u16> {
  let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
  let port = listener.local_addr()?.port();
  thread::spawn(move || {
    for stream in listener.incoming() {
      let Ok(stream) = stream else { break };
      thread::spawn(move || serve_fixture(stream));
    }
  });
  Ok(port)
}

/// Answers one connection to the fixture server.
fn serve_fixture(mut stream: TcpStream) -> io::Result<()> {
  let mut head = Vec::new();
  let mut byte = [0];
  while !head.ends_with(b"\r\n\r\n") && head.len() < 64 * 1024 && stream.read(&mut byte)? == 1 {
    head.push(byte[0]);
  }
  let head = String::from_utf8_lossy(&head);
  let key = head.lines().find_map(|line| {
    let (name, value) = line.split_once(':')?;
    name.eq_ignore_ascii_case("sec-websocket-key").then(|| value.trim())
  });
  let Some(key) = key else {
    let length = PAGE.len();
    let answer = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{PAGE}");
    return stream.write_all(answer.as_bytes());
  };
  // The accept value of the WebSocket handshake.
  let salted = format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
  let accept = STANDARD.encode(digest::digest(&digest::SHA1_FOR_LEGACY_USE_ONLY, salted.as_bytes()));
  let answer = format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n");
  stream.write_all(answer.as_bytes())?;
  // One short, unmasked text frame.
  stream.write_all(&[0x81, LIVE.len() as u8])?;
  stream.write_all(LIVE.as_bytes())?;
  io::copy(&mut stream, &mut io::sink()).map(drop)
}

/// Starts the server and the relay before it, prints the link and relays until the process is stopped.
fn main() -> io::Result<()> {
  // The server takes a free port of its own; the link names the relay's.
  let mut identity = Identity::generate(0)?;
  let computer = Computer::default();
  let serving = computer.clone();
  let server = Server::start(&identity, "Paired host".into(), move |call| serving.answer(call))?;
  server.previews().share(fixture()?, "Fixture page".into());
  let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
  identity.port = listener.local_addr()?.port();
  let mut output = io::stdout();
  writeln!(output, "{}", pairing_link(&identity, &[Ipv4Addr::LOCALHOST.to_string()]))?;
  output.flush()?;
  for phone in listener.incoming() {
    // A connection that cannot be passed on is closed, which the phone meets as a computer that left.
    let _ = phone.and_then(|phone| computer.relay.pass(phone, server.port()));
  }
  Ok(())
}
