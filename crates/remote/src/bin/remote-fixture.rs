//! A scripted computer for the end-to-end tests of the mobile apps. It serves the real server and protocol with the encoders the
//! desktop app uses (`ws_remote::detail`, reviews, the file and Git services), so that a phone that no longer understands the
//! computer fails a test. Nothing here calls an assistant or needs a credential: a message gets a made-up reply, and every request
//! that would have reached a model is counted instead.
//!
//! It prints its pairing link, then reads one command per line from its input and answers each with one line:
//!
//! | Command | Does |
//! | --- | --- |
//! | `effects` | prints how often each change was carried out, and how often a model would have been asked |
//! | `bytes` | prints the bytes that crossed the network, TLS included |
//! | `cut` | closes every connection, as a lost network does |
//! | `lose` | closes every connection after the next change, before its answer is sent |
//! | `revoke` | makes a new pairing secret, as "Unpair all phones" does |
//!
//! It ends when its input does, so that a test that stops never leaves it running.

use serde_json::{json, Value};
use std::{
  collections::BTreeMap,
  io::{self, BufRead as _, Read as _, Write as _},
  net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
  path::{Path, PathBuf},
  sync::{
    atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering},
    Arc, Mutex, MutexGuard, PoisonError,
  },
  thread,
  time::Duration,
};
use ws_conversation::{Conversation, Item, Request};
use ws_remote::{
  buffer, detail, file, folder, git_action, git_diff, git_stage, git_status, overview, pairing_link, review_of, save, summary, Call, Desktop,
  GitTasks, Identity, Method, Place, Server, Signal,
};

/// The word between two pieces of a made-up reply.
const WORD_PAUSE: Duration = Duration::from_millis(50);

/// How long a Git task is waited for before the phone is told that it still runs.
const TASK_PATIENCE: Duration = Duration::from_secs(5);

/// The made-up reply to a message.
const REPLY: &str = "The made up assistant read the message and changed nothing.";

/// One conversation with what the desktop keeps beside it.
struct Thread {
  conversation: Conversation,
  title: String,
  /// The messages waiting for the running turn to end.
  queued: Vec<String>,
  /// The phones watching it, told of every change.
  watchers: Vec<Signal>,
}

// Telling the phones.
impl Thread {
  /// Tells every watching phone that the conversation changed and forgets those that left.
  fn changed(&mut self) {
    self.watchers.retain(Signal::raise);
  }
}

/// Everything the fixture holds.
struct State {
  project: PathBuf,
  threads: Vec<Thread>,
  /// How often each change was carried out.
  effects: BTreeMap<&'static str, u64>,
  /// The sockets being relayed, so that they can be closed.
  open: Vec<TcpStream>,
}

// Finding and counting.
impl State {
  /// The conversation of this id, or what the phone is told when there is none.
  fn thread(&mut self, id: &str) -> Result<&mut Thread, String> {
    self.threads.iter_mut().find(|thread| thread.conversation.id == id).ok_or_else(|| "That conversation is gone.".to_string())
  }

  /// Notes that a change was carried out.
  fn count(&mut self, effect: &'static str) {
    *self.effects.entry(effect).or_default() += 1;
  }

  /// Closes every relayed connection.
  fn cut(&mut self) {
    for stream in self.open.drain(..) {
      let _ = stream.shutdown(Shutdown::Both);
    }
  }
}

/// What the server's threads share.
struct Computer {
  state: Mutex<State>,
  tasks: GitTasks,
  /// Set by `lose`, and taken by the next change.
  lose: AtomicBool,
  /// The bytes relayed in both directions.
  bytes: AtomicU64,
  /// The port of the server behind the relay, which a new pairing secret changes.
  server: AtomicU16,
}

// Locking.
impl Computer {
  /// The state, also after a thread panicked while holding it.
  fn state(&self) -> MutexGuard<'_, State> {
    self.state.lock().unwrap_or_else(PoisonError::into_inner)
  }
}

/// A conversation of the sample project with these entries.
fn sample(id: &str, title: &str, project: &Path, items: Vec<Item>) -> Thread {
  let mut conversation = Conversation::new(project.into(), project.into(), "assistant");
  conversation.id = id.into();
  conversation.items = items.into();
  Thread { conversation, title: title.into(), queued: Vec::new(), watchers: Vec::new() }
}

/// The conversations every run starts with: an idle one and one that waits for permission.
fn conversations(project: &Path) -> Vec<Thread> {
  let idle = sample("chat", "Talk", project, vec![Item::User { text: "Hello".into(), at: 1 }, Item::Reply { text: "Hello to you.".into(), at: 2 }]);
  let mut waiting = sample("approval", "Needs permission", project, vec![Item::User { text: "Remove the notes".into(), at: 1 }]);
  waiting.conversation.waiting.push(Request {
    id: "permission-1".into(),
    tool: "Bash".into(),
    summary: "Use Bash".into(),
    input: json!({ "command": "rm notes.txt" }),
    suggestions: Value::Null,
  });
  waiting.conversation.working = true;
  vec![idle, waiting]
}

/// The line of one conversation in the list.
fn line(thread: &Thread) -> Value {
  summary(&thread.conversation, &thread.title, "Sample")
}

/// Everything of one conversation, as the desktop encodes it.
fn shown(thread: &Thread) -> Value {
  detail(&thread.conversation, &thread.title, &thread.queued, "Sample")
}

/// The folder a request means: the sample project, named as a project or by one of its conversations.
fn root(state: &mut State, place: &Place) -> Result<PathBuf, String> {
  match (&place.project, &place.thread) {
    (Some(project), None) if Path::new(project) == state.project => Ok(state.project.clone()),
    (None, Some(thread)) => Ok(state.thread(thread)?.conversation.folder.clone()),
    _ => Err("That project is not open on your computer.".into()),
  }
}

/// Writes a made-up reply word by word, then takes up the next queued message. A message starting with `hold` keeps the turn
/// running until it is stopped, so that a test can act while the assistant works.
fn reply(computer: Arc<Computer>, id: String, message: String) {
  thread::spawn(move || {
    if message.starts_with("hold") {
      return;
    }
    for word in REPLY.split_inclusive(' ') {
      thread::sleep(WORD_PAUSE);
      let mut state = computer.state();
      let Ok(thread) = state.thread(&id) else { return };
      // A stop ends the reply where it is.
      if !thread.conversation.working {
        return;
      }
      thread.conversation.writing.push_str(word);
      thread.changed();
    }
    finish(&computer, &id);
  });
}

/// Ends the running turn, keeps what was written and starts the next queued message.
fn finish(computer: &Arc<Computer>, id: &str) {
  let mut state = computer.state();
  let Ok(thread) = state.thread(id) else { return };
  let written = std::mem::take(&mut thread.conversation.writing);
  if !written.is_empty() {
    thread.conversation.items.push(Item::Reply { text: written, at: 3 });
  }
  thread.conversation.working = false;
  let next = (!thread.queued.is_empty()).then(|| thread.queued.remove(0));
  if let Some(message) = next {
    start(computer.clone(), &mut state, id, message);
  } else {
    thread.changed();
  }
}

/// Begins a turn with this message, which is where a real computer would ask a model.
fn start(computer: Arc<Computer>, state: &mut State, id: &str, message: String) {
  state.count("inference");
  let Ok(thread) = state.thread(id) else { return };
  thread.conversation.items.push(Item::User { text: message.clone(), at: 3 });
  thread.conversation.working = true;
  thread.changed();
  reply(computer, id.to_string(), message);
}

/// Carries out one request and says what the phone gets.
fn carry_out(computer: &Arc<Computer>, method: &Method, changes: Option<Signal>) -> Result<Value, String> {
  let done = json!({});
  match method {
    Method::Overview => {
      let state = computer.state();
      let projects = [(state.project.to_string_lossy().into_owned(), "Sample".to_string())];
      Ok(overview(projects, state.threads.iter().map(line).collect()))
    }
    Method::Thread { thread } => Ok(shown(computer.state().thread(thread)?)),
    Method::Watch { thread } => {
      let mut state = computer.state();
      let thread = state.thread(thread)?;
      thread.watchers.extend(changes);
      Ok(shown(thread))
    }
    Method::Send { thread, text } => {
      let mut state = computer.state();
      let found = state.thread(thread)?;
      let queue = found.conversation.working;
      state.count("send");
      if queue {
        let found = state.thread(thread)?;
        found.queued.push(text.clone());
        found.changed();
      } else {
        start(computer.clone(), &mut state, thread, text.clone());
      }
      Ok(done)
    }
    Method::Stop { thread } => {
      let mut state = computer.state();
      let found = state.thread(thread)?;
      found.conversation.waiting.clear();
      found.conversation.working = false;
      found.conversation.writing.clear();
      found.changed();
      state.count("stop");
      Ok(done)
    }
    Method::Answer { thread, request, decision, revision } => {
      let mut state = computer.state();
      let found = state.thread(thread)?;
      let waiting = found.conversation.waiting.iter().find(|waiting| waiting.id == *request).ok_or("That was already answered.")?;
      review_of(waiting).permits(*decision, revision.as_deref()).map_err(|_| "The request changed. Review it again.")?;
      found.conversation.waiting.retain(|waiting| waiting.id != *request);
      found.conversation.working = false;
      found.conversation.items.push(Item::Notice { text: format!("{decision:?}"), event: None });
      found.changed();
      state.count("answer");
      Ok(done)
    }
    Method::EditQueued { thread, message, text } => {
      let mut state = computer.state();
      let found = state.thread(thread)?;
      let waiting = found.queued.iter_mut().find(|queued| *queued == message).ok_or("That message was already sent.")?;
      waiting.clone_from(text);
      found.changed();
      state.count("edit_queued");
      Ok(done)
    }
    Method::CancelQueued { thread, message } => {
      let mut state = computer.state();
      let found = state.thread(thread)?;
      let place = found.queued.iter().position(|queued| queued == message).ok_or("That message was already sent.")?;
      found.queued.remove(place);
      found.changed();
      state.count("cancel_queued");
      Ok(done)
    }
    Method::Folder { place, path } => {
      let root = root(&mut computer.state(), place)?;
      folder(&root, path).map_err(|_| "Not found.".to_string())
    }
    Method::File { place, path } => {
      let root = root(&mut computer.state(), place)?;
      file(&root, path).map_err(|_| "Not found.".to_string())
    }
    Method::Buffer { place, path, page } => {
      let root = root(&mut computer.state(), place)?;
      buffer(&root, path, *page, &Desktop::default()).map_err(|_| "Not found.".to_string())
    }
    Method::Save { place, path, edit } => {
      let root = root(&mut computer.state(), place)?;
      let saved = save(&root, path, edit, &Desktop::default(), None).map_err(|_| "The file could not be saved.".to_string())?;
      if saved["saved"] == true {
        computer.state().count("save");
      }
      Ok(saved)
    }
    Method::GitStatus { place, remote } => git_status(&root(&mut computer.state(), place)?, remote.as_deref()),
    Method::GitDiff { place, path, side } => git_diff(&root(&mut computer.state(), place)?, path, *side),
    Method::GitStage { place, path, side, revision, hunks } => {
      let root = root(&mut computer.state(), place)?;
      let staged = git_stage(&root, path, *side, revision, hunks)?;
      if staged["ok"] == true {
        computer.state().count("stage");
      }
      Ok(staged)
    }
    Method::GitTask { task } => Ok(computer.tasks.state(task, TASK_PATIENCE)),
    Method::GitRun { place, task, action } => {
      let root = root(&mut computer.state(), place)?;
      let (folder, action, counted) = (root.clone(), action.clone(), computer.clone());
      let asked = format!("{action:?}");
      let work = move || {
        let answer = git_action(&folder, &action, None);
        if answer["ok"] == true {
          counted.state().count("git_run");
        }
        answer
      };
      computer.tasks.run(task, &root, asked, work, TASK_PATIENCE)
    }
    _ => Err("The test computer does not serve this request.".to_string()),
  }
}

/// Answers a request of the phone. After `lose`, the next change is carried out and its connection closed before the answer.
fn answer(computer: &Arc<Computer>, call: Call) {
  let changes = matches!(
    call.method,
    Method::Send { .. }
      | Method::Stop { .. }
      | Method::Answer { .. }
      | Method::EditQueued { .. }
      | Method::CancelQueued { .. }
      | Method::Save { .. }
      | Method::GitStage { .. }
      | Method::GitRun { .. }
  );
  let value = carry_out(computer, &call.method, call.changes);
  if changes && computer.lose.swap(false, Ordering::SeqCst) {
    computer.state().cut();
  }
  let _ = call.reply.send(value);
}

/// Copies one direction of a relayed connection and counts it, then closes both ends.
fn pump(mut from: TcpStream, mut to: TcpStream, computer: &Computer) {
  let mut buffer = [0; 64 * 1024];
  while let Ok(read @ 1..) = from.read(&mut buffer) {
    computer.bytes.fetch_add(read as u64, Ordering::SeqCst);
    if to.write_all(&buffer[..read]).is_err() {
      break;
    }
  }
  let _ = from.shutdown(Shutdown::Both);
  let _ = to.shutdown(Shutdown::Both);
}

/// Passes one connection of the phone on to the server.
fn relay(computer: &Arc<Computer>, phone: TcpStream) -> io::Result<()> {
  let server = TcpStream::connect((Ipv4Addr::LOCALHOST, computer.server.load(Ordering::SeqCst)))?;
  phone.set_nodelay(true)?;
  server.set_nodelay(true)?;
  computer.state().open.extend([phone.try_clone()?, server.try_clone()?]);
  let (to_phone, to_server) = (phone.try_clone()?, server.try_clone()?);
  let (down, up) = (computer.clone(), computer.clone());
  thread::spawn(move || pump(server, to_phone, &down));
  thread::spawn(move || pump(phone, to_server, &up));
  Ok(())
}

/// Starts a server for this identity on a free port and points the relay at it.
fn serve(computer: &Arc<Computer>, identity: &Identity) -> io::Result<Server> {
  let handled = computer.clone();
  let server = Server::start(identity, "Fixture".into(), move |call| answer(&handled, call))?;
  computer.server.store(server.port(), Ordering::SeqCst);
  Ok(server)
}

/// Starts the server and the relay before it, prints the link and follows the commands until the input ends.
fn main() -> io::Result<()> {
  let mut arguments = std::env::args().skip(1);
  let project = match (arguments.next().as_deref(), arguments.next()) {
    (Some("--project"), Some(project)) => PathBuf::from(project),
    _ => {
      eprintln!("Usage: remote-fixture --project FOLDER");
      std::process::exit(2);
    }
  };
  let computer = Arc::new(Computer {
    state: Mutex::new(State { threads: conversations(&project), project, effects: BTreeMap::new(), open: Vec::new() }),
    tasks: GitTasks::default(),
    lose: AtomicBool::new(false),
    bytes: AtomicU64::new(0),
    server: AtomicU16::new(0),
  });
  // The server listens on a port of its own; the link names the relay's.
  let mut identity = Identity::generate(0)?;
  let mut server = serve(&computer, &identity)?;
  let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
  identity.port = listener.local_addr()?.port();
  println!("{}", pairing_link(&identity, &[Ipv4Addr::LOCALHOST.to_string()]));
  let relayed = computer.clone();
  thread::spawn(move || {
    for phone in listener.incoming() {
      // A connection that cannot be passed on is closed, which the phone meets as a computer that left.
      let _ = phone.and_then(|phone| relay(&relayed, phone));
    }
  });

  for command in io::stdin().lock().lines() {
    let reply = match command?.as_str() {
      "effects" => json!(computer.state().effects).to_string(),
      "bytes" => computer.bytes.load(Ordering::SeqCst).to_string(),
      "cut" => {
        computer.state().cut();
        "ok".to_string()
      }
      "lose" => {
        computer.lose.store(true, Ordering::SeqCst);
        "ok".to_string()
      }
      "revoke" => {
        identity.renew_token()?;
        // The server behind the relay keeps a port of its own, so the identity's port stays the relay's.
        let mut behind = identity.clone();
        behind.port = 0;
        drop(server);
        server = serve(&computer, &behind)?;
        computer.state().cut();
        "ok".to_string()
      }
      _ => "unknown".to_string(),
    };
    println!("{reply}");
    io::stdout().flush()?;
  }
  Ok(())
}
