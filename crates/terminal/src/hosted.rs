//! Sessions whose login shell belongs to the session host, so it keeps running while the app is closed. The emulator here is
//! built from the host's picture of the screen and then fed the same output, so everything a session offers works as it does
//! for a shell of this process. See `docs/session-host.md`.

use crate::{
  palette::Palette,
  session::{hosted_environment, DirectoryRefresh, ForegroundActivity, ForegroundSource, Link, Proxy, Session, Size},
  shell_integration::{nonce, CommandLog},
  InputState, SessionEvent, SessionOptions, DEFAULT_SCROLLBACK, MAX_SCROLLBACK,
};
use alacritty_terminal::{
  sync::FairMutex,
  term::{Config, Term},
  vte::ansi::Processor,
};
use serde_json::{json, Value};
use std::{
  io,
  path::{Path, PathBuf},
  sync::{
    atomic::{AtomicBool, AtomicU32, Ordering},
    mpsc, Arc, Mutex, OnceLock,
  },
  time::{Duration, Instant},
};
use ws_runtime::{Attached, Client, Event, Spawn};

/// How long a host that has to be started may take before the app uses a shell of its own instead.
const LAUNCH_LIMIT: Duration = Duration::from_secs(2);

/// How long closing a terminal may hold up the app while it quits.
const CLOSE_LIMIT: Duration = Duration::from_millis(500);

/// What is shown in a terminal whose host is gone.
const LOST_NOTICE: &[u8] = b"\x1b[0m\r\n[The session host stopped. This terminal's program can no longer be reached.]\r\n";

/// How long input the program is too busy to take is offered again before it is given up.
const BUSY_LIMIT: Duration = Duration::from_secs(1);

/// The pause between two such offers.
const BUSY_PAUSE: Duration = Duration::from_millis(20);

/// Set once the app is quitting: from then on a released session leaves its program running.
static KEEPING: AtomicBool = AtomicBool::new(false);

/// Leave hosted programs running when their sessions are released, because the app is ending and not the terminals.
pub fn keep_hosted_sessions() {
  KEEPING.store(true, Ordering::Release);
}

/// Whether released sessions leave their programs running.
pub(crate) fn keeping() -> bool {
  KEEPING.load(Ordering::Acquire)
}

/// What a session asks of the thread that talks to the host, so that typing never waits for an answer.
pub(crate) enum Request {
  Input(Vec<u8>),
  Resize(u16, u16),
  /// Accept input again after some was not delivered. It is a request so that everything typed before it stays discarded.
  Resume,
  /// Take control back from the window that has it.
  TakeControl,
  /// End the program; the sender is told once the host has done it.
  Close(Option<mpsc::SyncSender<()>>),
  /// Stop following and leave the program running.
  Detach,
}

/// Where the host of a data folder is and how to start it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionHost {
  /// The folder the host serves.
  pub folder: PathBuf,
  /// The host's executable.
  pub program: PathBuf,
}

/// A terminal the host kept, as the app that reopens finds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptTerminal {
  pub id: u64,
  /// The project folder it was opened for.
  pub owner: PathBuf,
  /// Its shell has ended.
  pub ended: bool,
  /// Another window or app is showing it.
  pub in_use: bool,
}

impl SessionHost {
  /// The terminals a running host holds, or `None` when no host runs; none is started to ask. An error means that a host may be
  /// there and did not answer, so its terminals are unknown and it is worth asking again. This waits for the host.
  pub fn kept(&self) -> io::Result<Option<Vec<KeptTerminal>>> {
    let mut client = match Client::connect(&self.folder) {
      Ok(client) => client,
      // No key or socket, or a socket nobody listens on any more: there is no host.
      Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused) => return Ok(None),
      Err(error) => return Err(error),
    };
    let terminals = client.list()?;
    Ok(Some(
      terminals
        .into_iter()
        .filter_map(|terminal| {
          let (owner, _) = read_note(&terminal.note)?;
          Some(KeptTerminal { id: terminal.id, owner, ended: terminal.exit.is_some(), in_use: terminal.owned })
        })
        .collect(),
    ))
  }

  /// End a kept terminal that nobody will show.
  pub fn discard(&self, id: u64) {
    let _ = Client::connect(&self.folder).and_then(|mut client| client.close(id));
  }

  /// Stop the host if no program runs on it, so the next start uses the executable of the version installed by then.
  pub fn shut_down_if_unused(&self) {
    let _ = Client::connect(&self.folder).and_then(|mut client| client.shutdown(false));
  }
}

/// The project and the shell integration key stored with a terminal; `None` for one this app did not make.
fn read_note(note: &str) -> Option<(PathBuf, String)> {
  let value: Value = serde_json::from_str(note).ok()?;
  Some((PathBuf::from(value.get("owner")?.as_str()?), value.get("key")?.as_str()?.to_owned()))
}

/// The input state of one session, shared by the thread that sends and the thread that reads events. The interface hears of a
/// change only, so any number of refusals make one notice.
#[derive(Clone)]
struct InputGate {
  state: Arc<Mutex<InputState>>,
  notify: Arc<dyn Fn(SessionEvent) + Send + Sync>,
}

impl InputGate {
  /// The current state.
  fn get(&self) -> InputState {
    *self.state.lock().unwrap_or_else(|error| error.into_inner())
  }

  /// Replaces the state with what `next` makes of it. A lost host is final.
  fn change(&self, next: impl FnOnce(InputState) -> InputState) {
    let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
    let previous = *state;
    if previous == InputState::Lost {
      return;
    }
    *state = next(previous);
    let changed = *state != previous;
    drop(state);
    if changed {
      (self.notify)(SessionEvent::InputState);
    }
  }
}

impl Session {
  /// Starts the login shell in the session host, for the project at `owner`. `options.program` is not used.
  pub fn spawn_hosted(
    host: &SessionHost,
    owner: &Path,
    options: SessionOptions,
    columns: usize,
    lines: usize,
    notify: impl Fn(SessionEvent) + Send + Sync + 'static,
  ) -> io::Result<Self> {
    let mut client = Client::connect_or_launch_within(&host.folder, &host.program, LAUNCH_LIMIT)?;
    let (environment, commands) = hosted_environment(&options);
    let key = if options.integration.is_some() { commands.nonce().to_owned() } else { nonce() };
    let spawn = Spawn {
      login: true,
      note: json!({ "owner": owner.to_string_lossy(), "key": key }).to_string(),
      directory: options.working_directory.clone(),
      environment: environment.into_iter().collect(),
      columns: columns.clamp(2, 1000) as u16,
      lines: lines.clamp(1, 1000) as u16,
      history: options.scrollback.unwrap_or(DEFAULT_SCROLLBACK).min(MAX_SCROLLBACK),
      ..Spawn::default()
    };
    let id = client.create(&spawn)?;
    let attached = client.attach(id, true).inspect_err(|_| {
      let _ = client.close(id);
    })?;
    Ok(Self::follow(client, id, attached, commands, options, Arc::new(notify)))
  }

  /// Shows a terminal the host kept. `options.environment` names the values an export must not repeat; nothing is started.
  pub fn reattach(host: &SessionHost, id: u64, options: SessionOptions, notify: impl Fn(SessionEvent) + Send + Sync + 'static) -> io::Result<Self> {
    let mut client = Client::connect(&host.folder)?;
    let attached = client.attach(id, true)?;
    if !attached.control {
      return Err(io::Error::other("Another window has control of this terminal."));
    }
    let commands = read_note(&attached.note).map_or_else(CommandLog::default, |(_, key)| CommandLog::new(key));
    Ok(Self::follow(client, id, attached, commands, options, Arc::new(notify)))
  }

  /// Says whether releasing this session leaves its hosted program running instead of ending it. A session that was attached but
  /// is not shown yet is released that way, so that dropping it on the way to the interface costs nobody their work.
  pub fn leave_running_on_release(&self, leave: bool) {
    self.leave_running.store(leave, Ordering::Release);
  }

  /// Whether the program goes on when the app ends.
  pub fn is_persistent(&self) -> bool {
    matches!(self.sender, Link::Hosted(_))
  }

  /// Ends a hosted program and waits for the host to confirm it, for a quitting app that must not leave idle shells behind.
  pub fn close_kept(&self) {
    let Link::Hosted(sender) = &self.sender else { return };
    let (done, confirmed) = mpsc::sync_channel(1);
    if sender.send(Request::Close(Some(done))).is_ok() {
      let _ = confirmed.recv_timeout(CLOSE_LIMIT);
    }
  }

  /// Builds the session of an attached terminal and starts the threads that carry its input and output.
  fn follow(
    mut client: Client,
    id: u64,
    attached: Attached,
    commands: CommandLog,
    options: SessionOptions,
    notify: Arc<dyn Fn(SessionEvent) + Send + Sync>,
  ) -> Self {
    let events = client.take_events();
    let commands = Arc::new(Mutex::new(commands));
    let palette = Arc::new(Mutex::new(options.palette.unwrap_or_else(Palette::dark)));
    let group = Arc::new(AtomicU32::new(attached.foreground.unwrap_or(0)));
    let foreground = Some(Arc::new(ForegroundActivity { source: ForegroundSource::Reported(group.clone()), title_activity: Mutex::new(None) }));
    let proxy = Proxy {
      commands: commands.clone(),
      notify: notify.clone(),
      exit_code: Arc::default(),
      sender: Arc::new(OnceLock::new()),
      palette: palette.clone(),
      foreground: foreground.clone(),
    };
    let (requests, queued) = mpsc::channel();
    let _ = proxy.sender.set(Link::Hosted(requests.clone()));
    let history = options.scrollback.unwrap_or(DEFAULT_SCROLLBACK).min(MAX_SCROLLBACK);
    let size = Size { columns: usize::from(attached.columns).max(2), lines: usize::from(attached.lines).max(1) };
    let term = Arc::new(FairMutex::new(Term::new(Config { scrolling_history: history, ..Config::default() }, &size, proxy.clone())));
    let mut parser: Processor = Processor::new();
    parser.advance(&mut *term.lock(), &attached.screen);
    // Set when this side ends the connection, so that the end of it is not taken for a lost host.
    let closing = Arc::new(AtomicBool::new(false));
    let gate = InputGate { state: Arc::default(), notify: notify.clone() };
    std::thread::spawn({
      let (closing, gate) = (closing.clone(), gate.clone());
      move || carry_requests(client, id, queued, &closing, &gate)
    });
    let exit_code = proxy.exit_code.clone();
    let session = Self {
      exit_code: exit_code.clone(),
      term: term.clone(),
      sender: Link::Hosted(requests),
      input_state: gate.state.clone(),
      palette,
      commands,
      secrets: options.environment.iter().map(|(_, value)| value.clone()).collect(),
      rows: Default::default(),
      child_id: attached.pid,
      foreground,
      leave_running: AtomicBool::new(false),
      // The host starts the login shell the way a terminal of this process does, through `login` on macOS.
      #[cfg(target_os = "macos")]
      login_shell_id: Some(Default::default()),
      notify: notify.clone(),
      directory_refresh: Arc::new(Mutex::new(DirectoryRefresh::default())),
    };
    if !attached.title.is_empty() {
      notify(SessionEvent::Title(attached.title));
    }
    let ended = attached.exit;
    std::thread::spawn(move || {
      if let Some(code) = ended {
        *exit_code.lock().unwrap_or_else(|error| error.into_inner()) = Some(code);
        notify(SessionEvent::Exit(Some(code)));
      }
      loop {
        // A program that opened a synchronized update and never closed it must not freeze the screen.
        let event = match parser.sync_timeout().sync_timeout() {
          Some(deadline) => events.recv_timeout(deadline.saturating_duration_since(Instant::now())),
          None => events.recv().map_err(Into::into),
        };
        match event {
          Ok(Event::Output { bytes, .. }) => {
            parser.advance(&mut *term.lock(), &bytes);
            notify(SessionEvent::Wakeup);
          }
          Ok(Event::Exited { code, .. }) => {
            *exit_code.lock().unwrap_or_else(|error| error.into_inner()) = Some(code);
            notify(SessionEvent::Exit(Some(code)));
          }
          Ok(Event::Foreground { group: reported, .. }) => group.store(reported, Ordering::Release),
          Ok(Event::ControlLost { .. }) => gate.change(|_| InputState::ReadOnly),
          Err(mpsc::RecvTimeoutError::Timeout) => {
            parser.stop_sync(&mut *term.lock());
            notify(SessionEvent::Wakeup);
          }
          Ok(Event::Disconnected) | Err(mpsc::RecvTimeoutError::Disconnected) => {
            if !closing.load(Ordering::Acquire) {
              gate.change(|_| InputState::Lost);
              group.store(0, Ordering::Release);
              parser.stop_sync(&mut *term.lock());
              parser.advance(&mut *term.lock(), LOST_NOTICE);
              notify(SessionEvent::Wakeup);
            }
            return;
          }
        }
      }
    });
    session
  }
}

/// Sends what the session asks for, one request after the other, until it is closed or released.
fn carry_requests(mut client: Client, id: u64, queued: mpsc::Receiver<Request>, closing: &AtomicBool, gate: &InputGate) {
  // The newest size of the view, given to the program when control comes back.
  let mut size = None;
  for request in queued {
    match request {
      // Delivering what follows a gap could run half a command, so nothing more is sent until the person has seen the notice.
      Request::Input(bytes) => {
        if matches!(gate.get(), InputState::Open | InputState::WrongSize) {
          send_input(&mut client, id, &bytes, gate);
        }
      }
      Request::Resize(columns, lines) => {
        size = Some((columns, lines));
        send_size(&mut client, id, (columns, lines), gate);
      }
      Request::Resume => gate.change(|state| match state {
        InputState::Refused | InputState::Unconfirmed => InputState::Open,
        state => state,
      }),
      Request::TakeControl => {
        if client.take_control(id).is_ok() {
          gate.change(|_| InputState::Open);
          if let Some(size) = size {
            send_size(&mut client, id, size, gate);
          }
        }
      }
      // The exit still has to arrive, so the connection stays until the session is released.
      Request::Close(done) => {
        let _ = client.close(id);
        if let Some(done) = done {
          let _ = done.send(());
        }
      }
      Request::Detach => break,
    }
  }
  closing.store(true, Ordering::Release);
}

/// Sends one piece of input. A busy program is offered it again for a while, which is safe because the host took none of it;
/// input whose fate is unknown is never sent twice.
fn send_input(client: &mut Client, id: u64, bytes: &[u8], gate: &InputGate) {
  let deadline = Instant::now() + BUSY_LIMIT;
  let error = loop {
    match client.input(id, bytes) {
      Ok(()) => return,
      Err(error) if error.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline => std::thread::sleep(BUSY_PAUSE),
      Err(error) => break error,
    }
  };
  let failed = match error.kind() {
    io::ErrorKind::PermissionDenied => InputState::ReadOnly,
    // The host said no, or the message was too large to be sent at all.
    io::ErrorKind::WouldBlock | io::ErrorKind::Other | io::ErrorKind::InvalidInput => InputState::Refused,
    _ => InputState::Unconfirmed,
  };
  gate.change(|state| if state == InputState::ReadOnly { state } else { failed });
}

/// Gives the program the size of the view and reports when it could not be given.
fn send_size(client: &mut Client, id: u64, (columns, lines): (u16, u16), gate: &InputGate) {
  let result = client.resize(id, columns, lines);
  gate.change(|state| match (result.map_err(|error| error.kind()), state) {
    (Err(io::ErrorKind::PermissionDenied), _) => InputState::ReadOnly,
    (Err(_), InputState::Open) => InputState::WrongSize,
    (Ok(()), InputState::WrongSize) => InputState::Open,
    (_, state) => state,
  });
}
