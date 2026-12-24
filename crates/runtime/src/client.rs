//! The side of the interface: connect to the host, ask it to start, attach to and close terminals, and receive what they print.

use crate::{
  protocol::{Frame, OLDEST_VERSION, REFUSAL_BUSY, REFUSAL_CONTROL, VERSION},
  server::{SOCKET_NAME, TOKEN_NAME},
};
use serde_json::{json, Map, Value};
use std::{
  io,
  os::unix::{net::UnixStream, process::CommandExt as _},
  path::{Path, PathBuf},
  process::{Command, Stdio},
  sync::mpsc,
  time::{Duration, Instant},
};

/// How long the host may take to answer a request.
const ANSWER_LIMIT: Duration = Duration::from_secs(10);

/// What to start in a new terminal.
#[derive(Clone, Debug, Default)]
pub struct Spawn {
  pub program: String,
  /// Start the user's login shell instead of `program`, the way a terminal of the app does.
  pub login: bool,
  /// Text of the client's own, kept with the terminal and handed back unread, so a later client can tell what it is.
  pub note: String,
  pub args: Vec<String>,
  pub directory: Option<PathBuf>,
  /// Every variable the program gets. The host adds none of its own, so the caller decides which credentials it receives.
  pub environment: Vec<(String, String)>,
  pub columns: u16,
  pub lines: u16,
  /// Lines of history to keep.
  pub history: usize,
}

/// One terminal of the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalInfo {
  pub id: u64,
  pub program: String,
  pub title: String,
  /// The exit status once the program ended.
  pub exit: Option<i32>,
  /// Whether a client has control of it.
  pub owned: bool,
  /// What the creator stored with it.
  pub note: String,
}

/// A terminal as it is at the moment of attaching.
#[derive(Clone, Debug)]
pub struct Attached {
  pub columns: u16,
  pub lines: u16,
  /// The number of the last output piece the screen includes; the next event carries the one after it.
  pub sequence: u64,
  pub title: String,
  pub exit: Option<i32>,
  /// Whether this client's keys and size count.
  pub control: bool,
  /// Feed this to a new emulator of the given size.
  pub screen: Vec<u8>,
  /// The process the host started on the terminal.
  pub pid: u32,
  /// The process group in the foreground, when the system tells.
  pub foreground: Option<u32>,
  /// What the creator stored with the terminal.
  pub note: String,
}

/// What the host says on its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
  Output {
    id: u64,
    sequence: u64,
    bytes: Vec<u8>,
  },
  Exited {
    id: u64,
    code: i32,
  },
  /// Another process group took the foreground of a terminal.
  Foreground {
    id: u64,
    group: u32,
  },
  /// Another client took control.
  ControlLost {
    id: u64,
  },
  /// The connection ended: the host stopped, or this client fell too far behind and has to connect and attach again.
  Disconnected,
}

/// A connection to the host.
pub struct Client {
  socket: UnixStream,
  answers: mpsc::Receiver<Frame>,
  events: mpsc::Receiver<Event>,
  number: u64,
}

/// An error the host or the protocol reported.
fn refused(message: impl Into<String>) -> io::Error {
  io::Error::other(message.into())
}

impl Client {
  /// Connects to the host of `folder` and agrees on a protocol version.
  pub fn connect(folder: &Path) -> io::Result<Self> {
    let token = std::fs::read_to_string(folder.join(TOKEN_NAME))?;
    Self::connect_with(folder, &token, (OLDEST_VERSION, VERSION))
  }

  /// [`Client::connect`] with a chosen key and version range.
  pub fn connect_with(folder: &Path, token: &str, versions: (u32, u32)) -> io::Result<Self> {
    let mut socket = UnixStream::connect(folder.join(SOCKET_NAME))?;
    socket.set_read_timeout(Some(ANSWER_LIMIT))?;
    Frame::new(json!({ "request": "hello", "token": token, "oldest": versions.0, "newest": versions.1 })).write_to(&mut socket)?;
    let welcome = Frame::read_from(&mut socket)?;
    if !welcome.flag("ok") {
      return Err(refused(welcome.text("error")));
    }
    socket.set_read_timeout(None)?;
    let mut reader = socket.try_clone()?;
    let (answer, answers) = mpsc::channel();
    let (event, events) = mpsc::channel();
    std::thread::spawn(move || {
      while let Ok(frame) = Frame::read_from(&mut reader) {
        let id = frame.number("id").unwrap_or(0);
        let sent = match frame.text("event") {
          "output" => event.send(Event::Output { id, sequence: frame.number("sequence").unwrap_or(0), bytes: frame.body }).is_ok(),
          "exited" => event.send(Event::Exited { id, code: frame.header.get("code").and_then(Value::as_i64).unwrap_or(-1) as i32 }).is_ok(),
          "control" => event.send(Event::ControlLost { id }).is_ok(),
          "foreground" => event.send(Event::Foreground { id, group: frame.number("group").unwrap_or(0) as u32 }).is_ok(),
          _ => answer.send(frame).is_ok(),
        };
        if !sent {
          break;
        }
      }
      let _ = event.send(Event::Disconnected);
    });
    Ok(Self { socket, answers, events, number: 0 })
  }

  /// Connects, starting `host` for `folder` first when none answers. The host gets an empty environment, so nothing of the
  /// app's own (a token, a key) stays in a process that outlives it.
  pub fn connect_or_launch(folder: &Path, host: &Path) -> io::Result<Self> {
    Self::connect_or_launch_within(folder, host, ANSWER_LIMIT)
  }

  /// [`Client::connect_or_launch`] that gives a new host only `limit` to start answering, for a caller that has a fallback and a
  /// person waiting.
  pub fn connect_or_launch_within(folder: &Path, host: &Path, limit: Duration) -> io::Result<Self> {
    if let Ok(client) = Self::connect(folder) {
      return Ok(client);
    }
    let mut child =
      Command::new(host).arg(folder).env_clear().process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    // The host is not waited for while it runs; this only collects it should it end while the app is open.
    std::thread::spawn(move || child.wait());
    let deadline = Instant::now() + limit;
    loop {
      match Self::connect(folder) {
        Ok(client) => return Ok(client),
        Err(error) if Instant::now() > deadline => return Err(error),
        Err(_) => std::thread::sleep(Duration::from_millis(20)),
      }
    }
  }

  /// The events that arrived and those still to come.
  pub fn events(&self) -> &mpsc::Receiver<Event> {
    &self.events
  }

  /// Hands the events to a thread of the caller's, which can then wait for them while this client sends requests.
  pub fn take_events(&mut self) -> mpsc::Receiver<Event> {
    std::mem::replace(&mut self.events, mpsc::channel().1)
  }

  /// Sends one request and waits for its answer.
  ///
  /// The kind of an error says what is known: `PermissionDenied` (not in control), `WouldBlock` (the program is busy) and `Other`
  /// are refusals of the host, so nothing was done; `TimedOut` and errors of the socket leave open whether it was.
  fn request(&mut self, mut header: Value, body: Vec<u8>) -> io::Result<Frame> {
    self.number += 1;
    header["number"] = self.number.into();
    Frame { header, body }.write_to(&mut self.socket)?;
    loop {
      let answer =
        self.answers.recv_timeout(ANSWER_LIMIT).map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "The session host did not answer."))?;
      // An answer to an earlier request that was given up on is skipped.
      if answer.number("reply") != Some(self.number) {
        continue;
      }
      if answer.flag("ok") {
        return Ok(answer);
      }
      let kind = match answer.text("refusal") {
        REFUSAL_CONTROL => io::ErrorKind::PermissionDenied,
        REFUSAL_BUSY => io::ErrorKind::WouldBlock,
        _ => io::ErrorKind::Other,
      };
      return Err(io::Error::new(kind, answer.text("error")));
    }
  }

  /// The terminals of the host, oldest first.
  pub fn list(&mut self) -> io::Result<Vec<TerminalInfo>> {
    let answer = self.request(json!({ "request": "list" }), Vec::new())?;
    let terminals = answer.header.get("terminals").and_then(Value::as_array).cloned().unwrap_or_default();
    Ok(
      terminals
        .into_iter()
        .map(|item| TerminalInfo {
          id: item["id"].as_u64().unwrap_or(0),
          program: item["program"].as_str().unwrap_or_default().to_owned(),
          title: item["title"].as_str().unwrap_or_default().to_owned(),
          exit: item["exit"].as_i64().map(|code| code as i32),
          owned: item["owned"].as_bool().unwrap_or(false),
          note: item["note"].as_str().unwrap_or_default().to_owned(),
        })
        .collect(),
    )
  }

  /// Starts a program in a new terminal and returns its number. It is not attached yet.
  pub fn create(&mut self, spawn: &Spawn) -> io::Result<u64> {
    let environment: Map<String, Value> = spawn.environment.iter().map(|(name, value)| (name.clone(), value.clone().into())).collect();
    let header = json!({
      "request": "create", "program": spawn.program, "args": spawn.args, "directory": spawn.directory, "environment": environment,
      "columns": spawn.columns, "lines": spawn.lines, "history": spawn.history, "login": spawn.login, "note": spawn.note,
    });
    self.request(header, Vec::new())?.number("id").ok_or_else(|| refused("The session host named no terminal."))
  }

  /// Follows a terminal from its current screen. With `control`, also takes it over if nobody has it.
  pub fn attach(&mut self, id: u64, control: bool) -> io::Result<Attached> {
    let answer = self.request(json!({ "request": "attach", "id": id, "control": control }), Vec::new())?;
    Ok(Attached {
      columns: answer.number("columns").unwrap_or(0) as u16,
      lines: answer.number("lines").unwrap_or(0) as u16,
      sequence: answer.number("sequence").unwrap_or(0),
      title: answer.text("title").to_owned(),
      exit: answer.header.get("exit").and_then(Value::as_i64).map(|code| code as i32),
      control: answer.flag("control"),
      pid: answer.number("pid").unwrap_or(0) as u32,
      foreground: answer.number("foreground").map(|group| group as u32),
      note: answer.text("note").to_owned(),
      screen: answer.body,
    })
  }

  /// Stops following a terminal. It keeps running.
  pub fn detach(&mut self, id: u64) -> io::Result<()> {
    self.request(json!({ "request": "detach", "id": id }), Vec::new()).map(drop)
  }

  /// Takes the keys and the size of a followed terminal from whoever has them.
  pub fn take_control(&mut self, id: u64) -> io::Result<()> {
    self.request(json!({ "request": "control", "id": id }), Vec::new()).map(drop)
  }

  /// Sends keys or a paste; only the owner may.
  pub fn input(&mut self, id: u64, bytes: &[u8]) -> io::Result<()> {
    self.request(json!({ "request": "input", "id": id }), bytes.to_vec()).map(drop)
  }

  /// Sets the size; only the owner may.
  pub fn resize(&mut self, id: u64, columns: u16, lines: u16) -> io::Result<()> {
    self.request(json!({ "request": "resize", "id": id, "columns": columns, "lines": lines }), Vec::new()).map(drop)
  }

  /// Ends the program of a terminal and forgets it.
  pub fn close(&mut self, id: u64) -> io::Result<()> {
    self.request(json!({ "request": "close", "id": id }), Vec::new()).map(drop)
  }

  /// Stops the host. Refused while a program still runs, unless `force` ends them all.
  pub fn shutdown(&mut self, force: bool) -> io::Result<()> {
    self.request(json!({ "request": "shutdown", "force": force }), Vec::new()).map(drop)
  }
}

impl Drop for Client {
  /// Close the connection so the reading thread ends; terminals keep running.
  fn drop(&mut self) {
    let _ = self.socket.shutdown(std::net::Shutdown::Both);
  }
}
