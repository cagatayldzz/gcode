//! One terminal of the host: the program on its pseudo-terminal, the emulator that knows what the screen shows, and the
//! clients that follow it. Everything a client is told about a terminal is queued under one lock, so it arrives in order.

use crate::{protocol::Frame, server::Connection, snapshot};
use alacritty_terminal::{
  event::{Event, EventListener, WindowSize},
  grid::Dimensions,
  term::{Config, Term},
  tty::{self, ChildEvent, EventedPty as _, EventedReadWrite as _, Options, Pty, Shell},
  vte::ansi::Processor,
};
use rustix::{
  event::{poll, PollFd, PollFlags, Timespec},
  process::{kill_process_group, Pid, Signal},
  termios::{tcsetwinsize, Winsize},
};
use serde_json::json;
use std::{
  collections::HashMap,
  fs::File,
  io::{self, Read as _, Write as _},
  path::PathBuf,
  sync::{mpsc, Arc, Mutex, MutexGuard},
  time::Duration,
};

/// How long a wait lasts before the child is checked, in a terminal that was just busy.
const POLL: Timespec = Timespec { tv_sec: 0, tv_nsec: 20_000_000 };

/// The longest such a wait grows to while a terminal stays silent. Output ends a wait at once, so only what comes without output is
/// noticed this much later: another program taking the terminal, and the exit of one whose terminal something else still holds.
const QUIET_POLL: Timespec = Timespec { tv_sec: 0, tv_nsec: 200_000_000 };

/// Pieces of input that may wait for a program that is not reading.
const INPUT_QUEUE: usize = 256;

/// The most lines of history a hosted terminal keeps.
const MAX_HISTORY: usize = 100_000;

/// Why a client without control is refused.
pub(crate) const NOT_OWNER: &str = "Another window has control of this terminal.";

/// Why input is refused while the queue of the program is full.
pub(crate) const NOT_READING: &str = "The program is not reading its input.";

/// What to start.
pub(crate) struct Start {
  pub program: String,
  /// Start the user's login shell and ignore `program` and `args`.
  pub login: bool,
  /// Text of the client's own, handed back unread.
  pub note: String,
  pub args: Vec<String>,
  pub directory: Option<PathBuf>,
  pub environment: HashMap<String, String>,
  pub columns: u16,
  pub lines: u16,
  pub history: usize,
}

/// Answers the questions programs ask the terminal, and keeps the title they set. The host is the terminal of record: clients
/// must not answer the same questions again.
#[derive(Clone)]
struct Listener {
  input: mpsc::SyncSender<Vec<u8>>,
  title: Arc<Mutex<String>>,
}

impl EventListener for Listener {
  /// Queue replies for the program and remember titles.
  fn send_event(&self, event: Event) {
    match event {
      Event::PtyWrite(text) => {
        let _ = self.input.try_send(text.into_bytes());
      }
      Event::Title(title) => *lock(&self.title) = title,
      Event::ResetTitle => lock(&self.title).clear(),
      _ => {}
    }
  }
}

/// A lock that stays usable after a panic elsewhere.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
  mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The size of a terminal in cells, as the emulator asks for it.
struct Size(usize, usize);

impl Dimensions for Size {
  fn total_lines(&self) -> usize {
    self.1
  }

  fn screen_lines(&self) -> usize {
    self.1
  }

  fn columns(&self) -> usize {
    self.0
  }
}

/// What changes while the program runs.
struct State {
  term: Term<Listener>,
  parser: Processor,
  /// The unfinished end of the output so far.
  pending: Vec<u8>,
  /// Counts the pieces of output, so a client can tell that none is missing.
  sequence: u64,
  /// The exit status once the program ended.
  exit: Option<i32>,
  followers: Vec<Arc<Connection>>,
  /// The connection whose keys and size count.
  owner: Option<u64>,
  /// The process group in the foreground, as followers were last told.
  foreground: Option<u32>,
}

/// A terminal the host owns.
pub(crate) struct Hosted {
  pub id: u64,
  pub program: String,
  note: String,
  state: Mutex<State>,
  title: Arc<Mutex<String>>,
  input: mpsc::SyncSender<Vec<u8>>,
  /// A handle of the pseudo-terminal, to change its size.
  master: File,
  child: u32,
}

impl Hosted {
  /// Starts the program and the threads that move its input and output.
  pub(crate) fn start(id: u64, start: Start) -> io::Result<Arc<Self>> {
    let (columns, lines) = (start.columns.max(2), start.lines.max(1));
    let options = Options {
      // No shell named is the login shell, started the way the system starts it for a terminal.
      shell: (!start.login).then(|| Shell::new(start.program.clone(), start.args)),
      working_directory: start.directory,
      env: start.environment,
      drain_on_exit: true,
    };
    let mut pty = tty::new(&options, window_size(columns, lines), 0)?;
    let child = pty.child().id();
    let master = pty.reader().try_clone()?;
    let writer = pty.reader().try_clone()?;
    let (input, queued) = mpsc::sync_channel::<Vec<u8>>(INPUT_QUEUE);
    let title = Arc::new(Mutex::new(String::new()));
    let listener = Listener { input: input.clone(), title: title.clone() };
    let config = Config { scrolling_history: start.history.min(MAX_HISTORY), ..Config::default() };
    let term = Term::new(config, &Size(columns as usize, lines as usize), listener);
    let state =
      State { term, parser: Processor::new(), pending: Vec::new(), sequence: 0, exit: None, followers: Vec::new(), owner: None, foreground: None };
    let hosted = Arc::new(Self { id, program: start.program, note: start.note, state: Mutex::new(state), title, input, master, child });
    std::thread::spawn(move || write_input(writer, queued));
    let reader = hosted.clone();
    std::thread::spawn(move || reader.read_output(pty));
    Ok(hosted)
  }

  /// Moves output to the emulator and the followers until the program ends.
  fn read_output(&self, mut pty: Pty) {
    let mut buffer = vec![0; 64 * 1024];
    let mut wait = POLL;
    let code = loop {
      // The exit is looked at first: whatever the program wrote before it is then drained below.
      let exited = pty.next_child_event().map(|ChildEvent::Exited(status)| exit_code(status));
      let mut read_any = false;
      let mut closed = false;
      let mut drained = 0;
      loop {
        match pty.reader().read(&mut buffer) {
          Ok(0) => {
            closed = true;
            break;
          }
          Ok(count) => {
            self.output(&buffer[..count]);
            read_any = true;
            drained += count;
            // A program that never stops writing must not keep the exit from being noticed, and something it left behind that
            // still writes must not keep the terminal from ending.
            if exited.is_none() || drained > 1 << 22 {
              break;
            }
          }
          Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
          Err(error) => {
            closed = error.kind() != io::ErrorKind::WouldBlock;
            break;
          }
        }
      }
      if let Some(code) = exited {
        break code;
      }
      self.watch_foreground();
      if closed {
        // Nothing has the terminal open any more; only the exit status is still to come.
        std::thread::sleep(Duration::from_millis(10));
      } else if !read_any {
        let mut fds = [PollFd::new(pty.reader(), PollFlags::IN)];
        // Each wait that runs out doubles the next one, so that an idle terminal wakes its thread a few times a second, not
        // fifty. Anything that ends a wait early starts again from the short one.
        wait = match poll(&mut fds, Some(&wait)) {
          Ok(0) => Timespec { tv_nsec: (wait.tv_nsec * 2).min(QUIET_POLL.tv_nsec), ..wait },
          _ => POLL,
        };
      }
    };
    let mut state = lock(&self.state);
    state.exit = Some(code);
    let frame = Frame::new(json!({ "event": "exited", "id": self.id, "code": code }));
    state.followers.iter().for_each(|follower| follower.send(frame.clone()));
  }

  /// The process group in the foreground of the terminal.
  fn foreground_group(&self) -> Option<u32> {
    rustix::termios::tcgetpgrp(&self.master).ok().map(|group| group.as_raw_pid() as u32)
  }

  /// Tells followers when another program takes the terminal: only the host holds the handle that knows.
  fn watch_foreground(&self) {
    let Some(group) = self.foreground_group() else { return };
    let mut state = lock(&self.state);
    if state.foreground.replace(group) == Some(group) {
      return;
    }
    let frame = Frame::new(json!({ "event": "foreground", "id": self.id, "group": group }));
    state.followers.iter().for_each(|follower| follower.send(frame.clone()));
  }

  /// Takes one piece of output into the emulator and passes it on.
  fn output(&self, bytes: &[u8]) {
    let mut state = lock(&self.state);
    let State { term, parser, pending, .. } = &mut *state;
    parser.advance(term, bytes);
    pending.extend_from_slice(bytes);
    let keep = snapshot::unfinished(pending);
    pending.drain(..pending.len() - keep);
    // An endless unfinished sequence, such as a huge clipboard string, is not worth keeping for later clients.
    if pending.len() > 1 << 16 {
      pending.clear();
    }
    state.sequence += 1;
    let frame = Frame { header: json!({ "event": "output", "id": self.id, "sequence": state.sequence }), body: bytes.to_vec() };
    state.followers.iter().for_each(|follower| follower.send(frame.clone()));
  }

  /// Makes `connection` a follower and queues its answer, the screen as it is now, ahead of any later output. With `control`
  /// it also becomes the owner if there is none.
  pub(crate) fn attach(&self, connection: &Arc<Connection>, request: u64, control: bool) {
    let mut state = lock(&self.state);
    // Output held back for a synchronized update was already sent to followers, so it has to be on the screen too.
    let State { term, parser, .. } = &mut *state;
    parser.stop_sync(term);
    state.followers.retain(|follower| follower.id != connection.id);
    state.followers.push(connection.clone());
    if control && state.owner.is_none() {
      state.owner = Some(connection.id);
    }
    let mut body = snapshot::snapshot(&state.term);
    body.extend_from_slice(&state.pending);
    let header = json!({
      "reply": request, "ok": true, "columns": state.term.columns(), "lines": state.term.screen_lines(), "sequence": state.sequence,
      "title": *lock(&self.title), "exit": state.exit, "control": state.owner == Some(connection.id),
      "pid": self.child, "foreground": self.foreground_group(), "note": self.note,
    });
    connection.send(Frame { header, body });
  }

  /// Stops following; an owner gives up control.
  pub(crate) fn detach(&self, connection: u64) {
    let mut state = lock(&self.state);
    state.followers.retain(|follower| follower.id != connection);
    if state.owner == Some(connection) {
      state.owner = None;
    }
  }

  /// Moves control to `connection` and tells the one that had it.
  pub(crate) fn take_control(&self, connection: u64) -> Result<(), &'static str> {
    let mut state = lock(&self.state);
    if !state.followers.iter().any(|follower| follower.id == connection) {
      return Err("Attach to the terminal before taking control of it.");
    }
    let previous = state.owner.replace(connection).filter(|previous| *previous != connection);
    if let Some(follower) = state.followers.iter().find(|follower| Some(follower.id) == previous) {
      follower.send(Frame::new(json!({ "event": "control", "id": self.id, "yours": false })));
    }
    Ok(())
  }

  /// Refuses what only the owner may do.
  fn owned_by(&self, connection: u64) -> Result<(), &'static str> {
    (lock(&self.state).owner == Some(connection)).then_some(()).ok_or(NOT_OWNER)
  }

  /// Sends keys or a paste from the owner to the program.
  pub(crate) fn input(&self, connection: u64, bytes: Vec<u8>) -> Result<(), &'static str> {
    self.owned_by(connection)?;
    self.input.try_send(bytes).map_err(|_| NOT_READING)
  }

  /// Gives the program the owner's size.
  pub(crate) fn resize(&self, connection: u64, columns: u16, lines: u16) -> Result<(), &'static str> {
    self.owned_by(connection)?;
    let (columns, lines) = (columns.clamp(2, 1000), lines.clamp(1, 1000));
    lock(&self.state).term.resize(Size(columns as usize, lines as usize));
    let size = Winsize { ws_col: columns, ws_row: lines, ws_xpixel: 0, ws_ypixel: 0 };
    tcsetwinsize(&self.master, size).map_err(|_| "The terminal could not be resized.")
  }

  /// Whether the program has not ended.
  pub(crate) fn running(&self) -> bool {
    lock(&self.state).exit.is_none()
  }

  /// Ends the program and everything in its process group.
  pub(crate) fn kill(&self) {
    let state = lock(&self.state);
    if let (None, Some(pid)) = (state.exit, Pid::from_raw(self.child as i32)) {
      let _ = kill_process_group(pid, Signal::KILL);
    }
  }

  /// What a list of terminals says about this one.
  pub(crate) fn describe(&self) -> serde_json::Value {
    let state = lock(&self.state);
    let title = lock(&self.title).clone();
    json!({ "id": self.id, "program": self.program, "title": title, "exit": state.exit, "owned": state.owner.is_some(), "note": self.note })
  }
}

/// Writes queued input, waiting when the program reads slowly.
fn write_input(mut writer: File, queued: mpsc::Receiver<Vec<u8>>) {
  for bytes in queued {
    let mut rest = bytes.as_slice();
    while !rest.is_empty() {
      match writer.write(rest) {
        Ok(count) => rest = &rest[count..],
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
          let mut fds = [PollFd::new(&writer, PollFlags::OUT)];
          let _ = poll(&mut fds, Some(&POLL));
        }
        Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
        Err(_) => return,
      }
    }
  }
}

/// The status a shell would report: the code, or 128 plus the signal.
fn exit_code(status: Option<std::process::ExitStatus>) -> i32 {
  use std::os::unix::process::ExitStatusExt as _;
  status.and_then(|status| status.code().or_else(|| status.signal().map(|signal| 128 + signal))).unwrap_or(-1)
}

/// The cell counts in the form the pseudo-terminal takes.
fn window_size(columns: u16, lines: u16) -> WindowSize {
  WindowSize { num_lines: lines, num_cols: columns, cell_width: 1, cell_height: 1 }
}
