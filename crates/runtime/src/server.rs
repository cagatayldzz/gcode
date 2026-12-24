//! The session host itself: one per user and data folder, listening on a socket only that user can open. It starts a program
//! only when a client asks for it, never again by itself, and keeps an ended terminal until a client closes it.

use crate::{
  hosted::{lock, Hosted, Start, NOT_OWNER, NOT_READING},
  protocol::{negotiate, Frame, OLDEST_VERSION, REFUSAL_BUSY, REFUSAL_CONTROL, VERSION},
};
use serde_json::{json, Value};
use std::{
  collections::{BTreeMap, HashMap},
  fs::{self, File, OpenOptions},
  io::{self, Read as _},
  net::Shutdown,
  os::unix::{
    fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _},
    net::{UnixListener, UnixStream},
  },
  path::{Path, PathBuf},
  sync::{
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    mpsc, Arc, Mutex,
  },
  time::Duration,
};

/// The socket in the host's folder.
pub const SOCKET_NAME: &str = "host.sock";

/// The file holding the key a client has to present.
pub const TOKEN_NAME: &str = "token";

/// The file whose lock says a host is running.
const LOCK_NAME: &str = "host.lock";

/// The most terminals one host keeps.
const MAX_TERMINALS: usize = 64;

/// Bytes that may wait for one client. A client further behind is disconnected, and gets the screen afresh when it attaches again.
const MAX_QUEUED_BYTES: usize = 64 << 20;

/// How long a new connection has to introduce itself.
const HELLO_LIMIT: Duration = Duration::from_secs(5);

/// One client, and what waits to be sent to it.
pub(crate) struct Connection {
  pub id: u64,
  queue: mpsc::Sender<Frame>,
  queued: Arc<AtomicUsize>,
  socket: UnixStream,
}

impl Connection {
  /// Queues a frame without ever waiting: a terminal must not stand still because one client does.
  pub(crate) fn send(&self, frame: Frame) {
    let size = frame.body.len() + 256;
    if self.queued.fetch_add(size, Ordering::AcqRel) + size > MAX_QUEUED_BYTES {
      let _ = self.socket.shutdown(Shutdown::Both);
      return;
    }
    let _ = self.queue.send(frame);
  }
}

/// What every connection works on.
struct Shared {
  terminals: Mutex<BTreeMap<u64, Arc<Hosted>>>,
  next_terminal: AtomicU64,
  token: String,
  folder: PathBuf,
  stopping: AtomicBool,
}

/// A bound host that is not serving yet.
pub struct Host {
  listener: UnixListener,
  shared: Arc<Shared>,
  /// Held for as long as the host lives.
  _lock: File,
}

/// A key nobody else can guess.
fn new_token() -> io::Result<String> {
  let mut bytes = [0; 32];
  File::open("/dev/urandom")?.read_exact(&mut bytes)?;
  Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Creates the host's folder, or checks that an existing one belongs to this user; nobody else may enter it.
fn private_folder(folder: &Path) -> io::Result<()> {
  fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
  let metadata = fs::symlink_metadata(folder)?;
  if !metadata.is_dir() || metadata.uid() != rustix::process::getuid().as_raw() {
    return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the session folder is not a folder of this user"));
  }
  fs::set_permissions(folder, fs::Permissions::from_mode(0o700))
}

impl Host {
  /// Takes the folder for this host: its lock, a new key and the socket. Fails with `AddrInUse` while another host runs.
  pub fn bind(folder: &Path) -> io::Result<Self> {
    private_folder(folder)?;
    let lock_file = OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(folder.join(LOCK_NAME))?;
    lock_file.try_lock().map_err(|_| io::Error::new(io::ErrorKind::AddrInUse, "a session host is already running"))?;
    // The lock is ours, so what is left of an earlier host can go.
    let socket = folder.join(SOCKET_NAME);
    let _ = fs::remove_file(&socket);
    let token = new_token()?;
    let token_file = folder.join(TOKEN_NAME);
    let _ = fs::remove_file(&token_file);
    io::Write::write_all(&mut OpenOptions::new().create_new(true).write(true).mode(0o600).open(&token_file)?, token.as_bytes())?;
    let listener = UnixListener::bind(&socket)?;
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;
    let shared =
      Shared { terminals: Mutex::default(), next_terminal: AtomicU64::new(1), token, folder: folder.to_path_buf(), stopping: AtomicBool::new(false) };
    Ok(Self { listener, shared: Arc::new(shared), _lock: lock_file })
  }

  /// Serves clients until one of them shuts the host down.
  pub fn run(self) -> io::Result<()> {
    let mut connections = 0;
    for stream in self.listener.incoming() {
      if self.shared.stopping.load(Ordering::Acquire) {
        break;
      }
      let Ok(stream) = stream else { continue };
      connections += 1;
      let shared = self.shared.clone();
      std::thread::spawn(move || {
        // A client that breaks off or talks nonsense only loses its own connection.
        let _ = serve_client(&shared, stream, connections);
      });
    }
    let _ = fs::remove_file(self.shared.folder.join(SOCKET_NAME));
    let _ = fs::remove_file(self.shared.folder.join(TOKEN_NAME));
    Ok(())
  }
}

/// Binds the host in `folder` and serves until it is shut down.
pub fn serve(folder: &Path) -> io::Result<()> {
  Host::bind(folder)?.run()
}

/// Compares without stopping at the first difference.
fn same_key(a: &str, b: &str) -> bool {
  a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |difference, (a, b)| difference | (a ^ b)) == 0
}

/// Checks who connected and which protocol to speak.
fn greet(shared: &Shared, hello: &Frame) -> Result<u32, &'static str> {
  if hello.text("request") != "hello" || !same_key(hello.text("token"), &shared.token) {
    return Err("The client could not be authenticated.");
  }
  let theirs = (hello.number("oldest").unwrap_or(0) as u32, hello.number("newest").unwrap_or(0) as u32);
  negotiate((OLDEST_VERSION, VERSION), theirs).ok_or("The app and the running session host speak versions that do not match.")
}

/// One connection from its greeting to its end.
fn serve_client(shared: &Shared, mut stream: UnixStream, id: u64) -> io::Result<()> {
  stream.set_read_timeout(Some(HELLO_LIMIT))?;
  let hello = Frame::read_from(&mut stream)?;
  match greet(shared, &hello) {
    Ok(version) => Frame::new(json!({ "ok": true, "version": version })).write_to(&mut stream)?,
    Err(error) => {
      return Frame::new(json!({ "ok": false, "error": error, "oldest": OLDEST_VERSION, "newest": VERSION })).write_to(&mut stream);
    }
  }
  stream.set_read_timeout(None)?;
  let (queue, frames) = mpsc::channel::<Frame>();
  let queued = Arc::new(AtomicUsize::new(0));
  let connection = Arc::new(Connection { id, queue, queued: queued.clone(), socket: stream.try_clone()? });
  let mut writer = stream.try_clone()?;
  let stopping_folder = shared.folder.clone();
  std::thread::spawn(move || {
    for frame in frames {
      let size = frame.body.len() + 256;
      let last = frame.flag("last");
      let failed = frame.write_to(&mut writer).is_err();
      if last {
        // The answer to a shutdown is out: a connection of our own wakes the listener so that it ends the process.
        let _ = UnixStream::connect(stopping_folder.join(SOCKET_NAME));
      }
      if failed || last {
        let _ = writer.shutdown(Shutdown::Both);
        break;
      }
      queued.fetch_sub(size, Ordering::AcqRel);
    }
  });
  let result = loop {
    match Frame::read_from(&mut stream) {
      Ok(frame) => handle(shared, &connection, frame),
      Err(error) => break Err(error),
    }
  };
  let terminals: Vec<_> = lock(&shared.terminals).values().cloned().collect();
  terminals.iter().for_each(|terminal| terminal.detach(id));
  result
}

/// Does one request and queues its answer.
fn handle(shared: &Shared, connection: &Arc<Connection>, frame: Frame) {
  let request = frame.number("number").unwrap_or(0);
  let ok = |mut answer: Value| {
    answer["reply"] = request.into();
    answer["ok"] = true.into();
    connection.send(Frame::new(answer));
  };
  let terminal = || {
    let id = frame.number("id").ok_or("The request names no terminal.")?;
    lock(&shared.terminals).get(&id).cloned().ok_or("That terminal is not there any more. It was not started again.")
  };
  let size = |key| frame.number(key).and_then(|value| u16::try_from(value).ok()).unwrap_or(0);
  let done: Result<(), String> = match frame.text("request") {
    "list" => {
      let terminals: Vec<Value> = lock(&shared.terminals).values().map(|terminal| terminal.describe()).collect();
      ok(json!({ "terminals": terminals }));
      Ok(())
    }
    "create" => create(shared, &frame).map(|id| ok(json!({ "id": id }))),
    "attach" => terminal().map(|terminal| terminal.attach(connection, request, frame.flag("control"))).map_err(Into::into),
    "detach" => terminal()
      .map(|terminal| {
        terminal.detach(connection.id);
        ok(json!({}));
      })
      .map_err(Into::into),
    "control" => terminal().and_then(|terminal| terminal.take_control(connection.id)).map(|()| ok(json!({}))).map_err(Into::into),
    "input" => terminal().and_then(|terminal| terminal.input(connection.id, frame.body.clone())).map(|()| ok(json!({}))).map_err(Into::into),
    "resize" => {
      terminal().and_then(|terminal| terminal.resize(connection.id, size("columns"), size("lines"))).map(|()| ok(json!({}))).map_err(Into::into)
    }
    "close" => terminal()
      .map(|terminal| {
        terminal.kill();
        lock(&shared.terminals).remove(&terminal.id);
        ok(json!({}));
      })
      .map_err(Into::into),
    "shutdown" => {
      let terminals = lock(&shared.terminals);
      let running = terminals.values().filter(|terminal| terminal.running()).count();
      if running > 0 && !frame.flag("force") {
        Err(format!("{running} terminals are still running."))
      } else {
        terminals.values().for_each(|terminal| terminal.kill());
        shared.stopping.store(true, Ordering::Release);
        connection.send(Frame::new(json!({ "reply": request, "ok": true, "last": true })));
        Ok(())
      }
    }
    _ => Err("The session host does not know this request.".to_owned()),
  };
  if let Err(error) = done {
    // A client acts differently on these two, so they are named apart from the text for people.
    let refusal = match error.as_str() {
      NOT_OWNER => Some(REFUSAL_CONTROL),
      NOT_READING => Some(REFUSAL_BUSY),
      _ => None,
    };
    connection.send(Frame::new(json!({ "reply": request, "ok": false, "error": error, "refusal": refusal })));
  }
}

/// Starts the program a client asked for, with exactly the variables it sent.
fn create(shared: &Shared, frame: &Frame) -> Result<u64, String> {
  let program = frame.text("program").to_owned();
  let login = frame.flag("login");
  if program.is_empty() && !login {
    return Err("No program was named.".to_owned());
  }
  let directory = frame.header.get("directory").and_then(Value::as_str).map(PathBuf::from);
  if directory.as_deref().is_some_and(|directory| !directory.is_dir()) {
    return Err("The folder to start in is not there.".to_owned());
  }
  let strings = |key: &str| -> Vec<String> {
    frame.header.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(|value| value.as_str().map(str::to_owned)).collect()
  };
  let environment: HashMap<String, String> = frame
    .header
    .get("environment")
    .and_then(Value::as_object)
    .into_iter()
    .flatten()
    .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
    .collect();
  let number = |key: &str| frame.number(key).unwrap_or(0);
  let start = Start {
    program,
    login,
    note: frame.text("note").to_owned(),
    args: strings("args"),
    directory,
    environment,
    columns: number("columns").min(1000) as u16,
    lines: number("lines").min(1000) as u16,
    history: number("history") as usize,
  };
  let mut terminals = lock(&shared.terminals);
  if shared.stopping.load(Ordering::Acquire) {
    return Err("The session host is shutting down.".to_owned());
  }
  if terminals.len() >= MAX_TERMINALS {
    return Err("The session host has too many terminals. Close one first.".to_owned());
  }
  let id = shared.next_terminal.fetch_add(1, Ordering::AcqRel);
  let terminal = Hosted::start(id, start).map_err(|error| format!("Could not start the program: {error}"))?;
  terminals.insert(id, terminal);
  Ok(id)
}
