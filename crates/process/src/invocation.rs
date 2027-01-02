//! What to run and how it ended.

use crate::cancel::{kill_group, CancelToken};
use std::{
  fmt,
  path::PathBuf,
  process::{Command, Stdio},
  sync::{Arc, Mutex, PoisonError},
  thread,
  time::{Duration, Instant},
};

/// How often a running program is checked for its end, a stop request and the time limit.
const POLL: Duration = Duration::from_millis(20);

/// How long the output is still read after the program ended. What it wrote is already in the pipes by then; only a helper it left
/// behind keeps them open longer.
const PIPE_GRACE: Duration = Duration::from_millis(500);

/// How much of each output channel is kept when the invocation does not say.
const DEFAULT_LIMIT: usize = 4 * 1024 * 1024;

/// A program to run. Built with the methods below and run with [`run`]. The program never reads from the keyboard.
#[derive(Clone, Debug)]
pub struct Invocation {
  program: String,
  arguments: Vec<String>,
  environment: Vec<(String, String)>,
  directory: Option<PathBuf>,
  timeout: Option<Duration>,
  limit: usize,
  /// What the activity log says about it; never the arguments, which may hold a credential.
  label: Option<String>,
  /// What the program reads from its standard input, which is then closed.
  input: Option<String>,
  /// Run again and again on a timer, so only a slow or impossible run is logged.
  routine: bool,
}

// Building.
impl Invocation {
  /// Run `program`, found the usual way on the path.
  pub fn new(program: impl Into<String>) -> Self {
    Self {
      program: program.into(),
      arguments: Vec::new(),
      environment: Vec::new(),
      directory: None,
      timeout: None,
      limit: DEFAULT_LIMIT,
      label: None,
      input: None,
      routine: false,
    }
  }

  /// Add arguments.
  pub fn args<I, S>(mut self, arguments: I) -> Self
  where
    I: IntoIterator<Item = S>,
    S: Into<String>,
  {
    self.arguments.extend(arguments.into_iter().map(Into::into));
    self
  }

  /// Set a variable for this program only.
  pub fn env(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
    self.environment.push((name.into(), value.into()));
    self
  }

  /// Run in `directory`.
  pub fn current_dir(mut self, directory: impl Into<PathBuf>) -> Self {
    self.directory = Some(directory.into());
    self
  }

  /// Stop the program, and what it started, when it runs longer than `timeout`.
  pub fn timeout(mut self, timeout: Duration) -> Self {
    self.timeout = Some(timeout);
    self
  }

  /// Keep at most `bytes` of each output channel; the rest is read and dropped so the program never blocks on a full pipe.
  pub fn limit(mut self, bytes: usize) -> Self {
    self.limit = bytes;
    self
  }

  /// The words the activity log uses for this run. Without it the log names only the program.
  pub fn label(mut self, label: impl Into<String>) -> Self {
    self.label = Some(label.into());
    self
  }

  /// Marks a run that repeats on a timer: an ordinary end, also an unsuccessful one, is not written to the activity log.
  pub fn routine(mut self) -> Self {
    self.routine = true;
    self
  }

  /// Give the program `text` on its standard input and close it.
  pub fn input(mut self, text: impl Into<String>) -> Self {
    self.input = Some(text.into());
    self
  }

  /// The program, as the log and the messages name it.
  pub fn program(&self) -> &str {
    &self.program
  }
}

/// What a program that ran to its end wrote and how it ended.
#[derive(Clone, Debug)]
pub struct Output {
  /// The exit code, or `None` when a signal ended the program.
  pub code: Option<i32>,
  /// Whether the program ended without an error.
  pub success: bool,
  pub stdout: String,
  pub stderr: String,
  /// Either channel was longer than the limit.
  pub truncated: bool,
}

// Reading what came out.
impl Output {
  /// The last line of the error channel, or of the output when that is empty: what to show when the program failed.
  pub fn last_line(&self) -> String {
    let text = if self.stderr.trim().is_empty() { &self.stdout } else { &self.stderr };
    text.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or_default().trim().to_owned()
  }
}

/// Why a program did not run to its end.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Failure {
  /// The program could not be started: it is missing, or it may not be run.
  NotStarted(String),
  /// It ran longer than the time limit and was stopped.
  TimedOut(Duration),
  /// A stop was asked for and the program was stopped.
  Cancelled,
}

// Said the way the interface shows it.
impl fmt::Display for Failure {
  /// A sentence a person can read.
  fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::NotStarted(reason) => write!(formatter, "Could not run it: {reason}"),
      Self::TimedOut(limit) => write!(formatter, "It did not finish within {} seconds and was stopped.", limit.as_secs().max(1)),
      Self::Cancelled => formatter.write_str(crate::CANCELLED),
    }
  }
}

// What went wrong, to follow a sentence of the caller's own ("Could not start the simulator: …").
impl Failure {
  /// The cause alone: the system's reason when the program could not start, else the whole sentence.
  pub fn detail(&self) -> String {
    match self {
      Self::NotStarted(reason) => reason.clone(),
      other => other.to_string(),
    }
  }
}

impl std::error::Error for Failure {}

/// Keep a console program from opening a window of its own on Windows, which it does when the app that starts it has no console.
/// The programs it starts in turn share its hidden console. Does nothing elsewhere.
pub fn hide_console(command: &mut Command) {
  // `CREATE_NO_WINDOW` of the system's process creation flags.
  #[cfg(windows)]
  std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000);
  #[cfg(not(windows))]
  let _ = command;
}

/// Make the command the leader of a new process group, where the system has them, so that stopping it also stops its helpers.
pub fn own_group(command: &mut Command) {
  #[cfg(unix)]
  std::os::unix::process::CommandExt::process_group(command, 0);
  #[cfg(not(unix))]
  let _ = command;
}

/// What was read from a channel so far, and whether it was longer than the limit.
type Collected = Arc<Mutex<(Vec<u8>, bool)>>;

/// A channel being read on its own thread.
struct Reader {
  collected: Collected,
  thread: thread::JoinHandle<()>,
}

/// Reads a channel to its end on its own thread, keeping the first `limit` bytes. The bytes are shared as they arrive, so they can be
/// taken while the channel is still open.
fn drain(channel: impl std::io::Read + Send + 'static, limit: usize) -> Reader {
  let collected = Collected::default();
  let shared = collected.clone();
  let thread = thread::spawn(move || {
    let (mut buffer, mut channel) = ([0u8; 8192], channel);
    loop {
      match channel.read(&mut buffer) {
        Ok(0) | Err(_) => break,
        Ok(read) => {
          let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
          let room = limit.saturating_sub(guard.0.len());
          guard.0.extend_from_slice(&buffer[..read.min(room)]);
          guard.1 |= read > room;
        }
      }
    }
  });
  Reader { collected, thread }
}

/// How long a routine run takes before it is worth a line in the log.
const LOOK_SLOW_MS: u128 = 2_000;

/// Runs the program to its end and collects what it wrote. A stop request on `cancel` or the time limit ends it and everything it
/// started. The run is recorded in the activity log with how long it took and how it ended.
pub fn run(invocation: &Invocation, cancel: Option<&CancelToken>) -> Result<Output, Failure> {
  let label = invocation.label.clone().unwrap_or_else(|| invocation.program.clone());
  if invocation.routine {
    // `lsof` ends with an error when it finds nothing, which is an answer here and not a failure.
    return ws_activity::timed_quiet(
      "process",
      LOOK_SLOW_MS,
      || label,
      || run_untimed(invocation, cancel),
      |result| result.as_ref().map_or_else(|failure| format!("not run: {failure}"), |_| "ok".into()),
    );
  }
  ws_activity::timed(
    "process",
    || label,
    || run_untimed(invocation, cancel),
    |result| match result {
      Ok(output) if output.success => "ok".into(),
      Ok(output) => format!("failed ({})", output.code.map_or_else(|| "signal".to_owned(), |code| code.to_string())),
      Err(failure) => format!("not run: {failure}"),
    },
  )
}

/// The run itself, without the log line.
fn run_untimed(invocation: &Invocation, cancel: Option<&CancelToken>) -> Result<Output, Failure> {
  // A stop that was asked for before the start means the program never runs.
  if cancel.is_some_and(CancelToken::is_cancelled) {
    return Err(Failure::Cancelled);
  }
  let mut command = Command::new(&invocation.program);
  command.args(&invocation.arguments).envs(invocation.environment.iter().map(|(name, value)| (name, value)));
  command.stdin(if invocation.input.is_some() { Stdio::piped() } else { Stdio::null() });
  command.stdout(Stdio::piped()).stderr(Stdio::piped());
  if let Some(directory) = &invocation.directory {
    command.current_dir(directory);
  }
  // Its own group lets a stop reach the helpers it started.
  own_group(&mut command);
  // A console window must not flash up for a program whose output is read here.
  hide_console(&mut command);
  let mut child = command.spawn().map_err(|error| Failure::NotStarted(error.to_string()))?;
  let id = child.id();
  // Written on a thread of its own, so that a program that does not read cannot hold up the time limit.
  if let Some((mut channel, text)) = child.stdin.take().zip(invocation.input.clone()) {
    thread::spawn(move || {
      // A program that ended without reading says why itself.
      let _ = std::io::Write::write_all(&mut channel, text.as_bytes());
    });
  }
  let readers =
    (child.stdout.take().map(|channel| drain(channel, invocation.limit)), child.stderr.take().map(|channel| drain(channel, invocation.limit)));
  let started = Instant::now();
  // Poll for the end, a stop request and the time limit; a program that is stopped is still waited for, so it leaves no zombie.
  let mut stopped = None;
  let status = loop {
    match child.try_wait() {
      Ok(Some(status)) => break Some(status),
      Ok(None) => {}
      Err(error) => return Err(Failure::NotStarted(error.to_string())),
    }
    if stopped.is_none() {
      if cancel.is_some_and(CancelToken::is_cancelled) {
        stopped = Some(Failure::Cancelled);
      } else if invocation.timeout.is_some_and(|limit| started.elapsed() >= limit) {
        stopped = Some(Failure::TimedOut(invocation.timeout.unwrap_or_default()));
      }
      if stopped.is_some() {
        kill_group(id);
        // The group may not exist where groups are not supported; the program itself is killed as well.
        let _ = child.kill();
      }
    }
    thread::sleep(POLL);
  };
  // A helper the program left behind (an SSH master, a credential cache) may hold the pipes open for as long as it lives, so the wait
  // for them ends after a moment, at the time limit or on a stop request. A reader left waiting ends with the helper.
  let ended = Instant::now();
  let open = |reader: &Option<Reader>| reader.as_ref().is_some_and(|reader| !reader.thread.is_finished());
  while (open(&readers.0) || open(&readers.1))
    && ended.elapsed() < PIPE_GRACE
    && invocation.timeout.is_none_or(|limit| started.elapsed() < limit)
    && !cancel.is_some_and(CancelToken::is_cancelled)
  {
    thread::sleep(POLL);
  }
  let collect = |reader: Option<Reader>| {
    reader.map(|reader| std::mem::take(&mut *reader.collected.lock().unwrap_or_else(PoisonError::into_inner))).unwrap_or_default()
  };
  let ((stdout, cut_out), (stderr, cut_err)) = (collect(readers.0), collect(readers.1));
  // A program that ended on its own in spite of the request succeeded or failed by itself; only a stopped one is reported as stopped.
  if let Some(failure) = stopped.filter(|_| status.is_some_and(|status| !status.success())) {
    return Err(failure);
  }
  let status = status.ok_or_else(|| Failure::NotStarted("the program's end could not be read".into()))?;
  Ok(Output {
    code: status.code(),
    success: status.success(),
    stdout: String::from_utf8_lossy(&stdout).into_owned(),
    stderr: String::from_utf8_lossy(&stderr).into_owned(),
    truncated: cut_out || cut_err,
  })
}
