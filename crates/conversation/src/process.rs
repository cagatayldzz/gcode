//! The assistant's process: lines written to it, events read from it.

use crate::{relay, Event, Protocol, Request};
use futures::channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use serde::{Deserialize, Serialize};
use std::{
  fs::File,
  io::{BufRead as _, BufReader, Read as _, Seek as _, SeekFrom, Write as _},
  path::{Path, PathBuf},
  process::{Child, ChildStdin, Command, Stdio},
  sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
  },
  time::Instant,
};

/// What the login shell runs.
const LAUNCH: &str = include_str!("../scripts/launch.sh");

/// How much of the error output is kept to explain an early end.
const ERROR_LIMIT: u64 = 16_000;

/// Where a handed over conversation is described, in its relay folder. Development builds share the folder with releases, but each
/// takes over only its own turns.
const HANDOFF: &str = if cfg!(debug_assertions) { "handoff-dev.json" } else { "handoff.json" };

/// How to run an assistant so that it outlives the app.
#[derive(Clone, Debug)]
pub struct Relayed {
  /// The executable that runs as the relay: the app itself (see `run_relay`).
  pub executable: PathBuf,
  /// The relay folder of the conversation.
  pub folder: PathBuf,
}

/// How to start an assistant.
#[derive(Clone, Debug)]
pub struct Start {
  /// The program and its arguments, as `login_shell` or a wrapper of it gives them.
  pub program: (String, Vec<String>),
  pub folder: PathBuf,
  pub environment: Vec<(String, String)>,
  /// `None` ties the assistant to this process.
  pub relay: Option<Relayed>,
  /// What the lines the program writes mean.
  pub protocol: &'static dyn Protocol,
}

impl Start {
  /// The program and arguments that run `program` through the user's login shell.
  pub fn login_shell(program: &str, arguments: &[String]) -> (String, Vec<String>) {
    // Only shells that understand the script; another one (fish) is replaced by the system's.
    let shell = std::env::var("SHELL").ok().filter(|shell| shell.ends_with("zsh") || shell.ends_with("bash"));
    let shell = shell.unwrap_or_else(|| "/bin/sh".to_string());
    // Interactive as well as login: many set their PATH in the interactive file.
    let mut words = vec!["-l".into(), "-i".into(), "-c".into(), LAUNCH.into(), "launch".into(), program.to_string()];
    words.extend(arguments.iter().cloned());
    (shell, words)
  }
}

/// What a version of the app leaves for the next one about a turn that goes on.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Handoff {
  /// The name of the run folder, and how much of its output is already in the transcript.
  pub run: String,
  pub position: u64,
  /// The parts of the turn that are not saved with a conversation.
  pub writing: String,
  pub pondering: String,
  pub waiting: Vec<Request>,
  /// The running turn, for a program that has to be told which one to stop.
  pub turn: Option<String>,
  /// Messages that wait for the turn to end.
  pub later: Vec<String>,
  /// Messages that were kept back for the user to send or discard.
  pub unsent: Vec<String>,
  /// The files the turn has to itself, and the tools that wait for theirs as request and file.
  pub held: Vec<PathBuf>,
  pub blocked: Vec<(String, PathBuf)>,
}

/// A running assistant. Dropping it ends the process, unless it was handed over.
pub struct Process(Link);

/// How the app reaches the assistant.
enum Link {
  /// Through pipes of a child of this process.
  Direct { child: Child, input: ChildStdin },
  /// Through the files of a relay. `_owner` keeps the relay going for as long as this is held.
  Relayed { run: PathBuf, input: File, _owner: File, relay: Option<Child>, released: Arc<AtomicBool>, handed_over: bool },
}

impl Process {
  /// Starts the assistant and reads it on a thread of its own until it ends.
  pub fn start(start: &Start) -> Result<(Self, UnboundedReceiver<Event>), String> {
    match &start.relay {
      Some(relayed) => Self::start_relayed(start, relayed),
      None => Self::start_direct(start),
    }
  }

  /// Starts the assistant as a child that is read through its pipes.
  fn start_direct(start: &Start) -> Result<(Self, UnboundedReceiver<Event>), String> {
    let mut child = Command::new(&start.program.0)
      .args(&start.program.1)
      .current_dir(&start.folder)
      .envs(start.environment.iter().map(|(name, value)| (name, value)))
      .stdin(Stdio::piped())
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .spawn()
      .map_err(|error| error.to_string())?;
    let (Some(input), Some(output), Some(errors)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
      return Err("The process has no pipes.".into());
    };
    let (sender, receiver) = unbounded();
    let protocol = start.protocol;
    let said = std::thread::spawn(move || {
      let mut text = String::new();
      let mut errors = errors;
      let _ = (&mut errors).take(ERROR_LIMIT).read_to_string(&mut text);
      // Read the rest too, so that a talkative program is never stuck on a full pipe.
      let _ = std::io::copy(&mut errors, &mut std::io::sink());
      text
    });
    std::thread::spawn(move || {
      for line in BufReader::new(output).lines().map_while(Result::ok) {
        // The events of one line stay together, as in a relayed run. A line that shows nothing is passed on too: the app tells from
        // it that the turn still moves. The position only matters to a relayed run.
        if !protocol.is_heartbeat(&line) && sender.unbounded_send(Event::Line(protocol.parse(&line), 0)).is_err() {
          return;
        }
      }
      let _ = sender.unbounded_send(Event::Closed(said.join().unwrap_or_default().trim().to_string()));
    });
    Ok((Self(Link::Direct { child, input }), receiver))
  }

  /// Starts the assistant behind a relay of its own.
  fn start_relayed(start: &Start, relayed: &Relayed) -> Result<(Self, UnboundedReceiver<Event>), String> {
    if relay::busy_elsewhere(&relayed.folder) {
      return Err("This conversation is running in another window of the app.".into());
    }
    let owner = relay::join(&relayed.folder).map_err(|error| error.to_string())?;
    let _ = std::fs::remove_file(relayed.folder.join(HANDOFF));
    let run = relay::new_run(&relayed.folder).map_err(|error| error.to_string())?;
    let mut command = Command::new(&relayed.executable);
    command
      .arg(relay::ARGUMENT)
      .arg(&run)
      .arg(&start.program.0)
      .args(&start.program.1)
      .current_dir(&start.folder)
      .envs(start.environment.iter().map(|(name, value)| (name, value)))
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null());
    // A group of its own, so that what ends the app's group leaves the turn running.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let child = command.spawn().map_err(|error| error.to_string())?;
    Self::follow(run, owner, Some(child), 0, start.protocol)
  }

  /// Takes over the turn an earlier version of the app left running; `None` when there is none or another app has it.
  pub fn attach(folder: &Path, protocol: &'static dyn Protocol) -> Option<(Self, UnboundedReceiver<Event>, Handoff)> {
    // Renamed first: only one window gets it, and a later start must not apply the same output again.
    let taken = folder.join(format!("{HANDOFF}.{}", std::process::id()));
    std::fs::rename(folder.join(HANDOFF), &taken).ok()?;
    let bytes = std::fs::read(&taken).ok();
    let _ = std::fs::remove_file(taken);
    let handoff: Handoff = serde_json::from_slice(&bytes?).ok()?;
    let owner = relay::join(folder).ok()?;
    let run = folder.join(&handoff.run);
    if handoff.run.is_empty() || !run.is_dir() {
      return None;
    }
    let (process, events) = Self::follow(run, owner, None, handoff.position, protocol).ok()?;
    Some((process, events, handoff))
  }

  /// Reads the output of a run from `position` on a thread of its own.
  fn follow(
    run: PathBuf,
    owner: File,
    child: Option<Child>,
    position: u64,
    protocol: &'static dyn Protocol,
  ) -> Result<(Self, UnboundedReceiver<Event>), String> {
    let input = relay::append(&run.join(relay::INPUT)).map_err(|error| error.to_string())?;
    let mut output = File::open(run.join(relay::OUTPUT)).map_err(|error| error.to_string())?;
    output.seek(SeekFrom::Start(position)).map_err(|error| error.to_string())?;
    let (sender, receiver) = unbounded();
    let released = Arc::new(AtomicBool::new(false));
    let (stopped, folder) = (released.clone(), run.clone());
    std::thread::spawn(move || tail(&folder, output, position, &sender, &stopped, protocol));
    Ok((Self(Link::Relayed { run, input, _owner: owner, relay: child, released, handed_over: false }), receiver))
  }

  /// Leaves the turn running for the next version of the app. `handoff` says what was read of it; the run is filled in here. A direct
  /// process cannot be left, which the answer says.
  pub fn hand_over(mut self, mut handoff: Handoff) -> Result<(), String> {
    let Link::Relayed { run, handed_over, .. } = &mut self.0 else { return Err("This assistant ends with the app.".into()) };
    let (Some(folder), Some(name)) = (run.parent(), run.file_name()) else { return Err("The run has no folder.".into()) };
    handoff.run = name.to_string_lossy().into_owned();
    let bytes = serde_json::to_vec(&handoff).map_err(|error| error.to_string())?;
    ws_storage::write_private(&folder.join(HANDOFF), &bytes).map_err(|error| error.to_string())?;
    *handed_over = true;
    Ok(())
  }

  /// Writes one line to the assistant.
  pub fn send(&mut self, line: &str) -> Result<(), String> {
    let written = match &mut self.0 {
      Link::Direct { input, .. } => writeln!(input, "{line}").and_then(|()| input.flush()),
      // One write per line, so that the relay never takes a part for the whole.
      Link::Relayed { input, .. } => input.write_all(format!("{line}\n").as_bytes()),
    };
    written.map_err(|error| error.to_string())
  }
}

/// Sends the events of a relayed run, each line with the position behind it, until the run ends or nobody listens.
fn tail(run: &Path, output: File, mut position: u64, sender: &UnboundedSender<Event>, released: &AtomicBool, protocol: &'static dyn Protocol) {
  let mut reader = BufReader::new(output);
  let mut line = Vec::new();
  let since = Instant::now();
  let mut ending = false;
  let mut pace = relay::Pace::new();
  while !released.load(Ordering::SeqCst) && !sender.is_closed() {
    match reader.read_until(b'\n', &mut line) {
      Ok(0) | Err(_) => {
        // The end is looked for before the last read, so that nothing written just before it is missed.
        if ending {
          break;
        }
        ending = relay::ended(run, since);
        if !ending {
          pace.wait();
        }
      }
      // A line that is still being written is kept until its end arrives.
      Ok(_) if line.last() != Some(&b'\n') => pace.arrived(),
      Ok(_) => {
        pace.arrived();
        position += line.len() as u64;
        let text = String::from_utf8_lossy(&line);
        // A heartbeat is not passed on, or a stuck turn would look busy; the next line's position covers it.
        if !protocol.is_heartbeat(text.trim_end()) && sender.unbounded_send(Event::Line(protocol.parse(text.trim_end()), position)).is_err() {
          return;
        }
        line.clear();
      }
    }
  }
  if !released.load(Ordering::SeqCst) {
    let mut said = Vec::new();
    if let Ok(errors) = File::open(run.join(relay::ERRORS)) {
      let _ = errors.take(ERROR_LIMIT).read_to_end(&mut said);
    }
    let _ = sender.unbounded_send(Event::Closed(String::from_utf8_lossy(&said).trim().to_string()));
  }
}

impl Drop for Process {
  /// Ends the assistant, except one that was handed over to the next version.
  fn drop(&mut self) {
    match &mut self.0 {
      Link::Direct { child, .. } => {
        let _ = child.kill();
        let _ = child.wait();
      }
      Link::Relayed { run, relay: child, released, handed_over, .. } => {
        released.store(true, Ordering::SeqCst);
        if !*handed_over {
          relay::stop(run);
          // Collected on another thread: the relay takes a moment to notice.
          if let Some(mut child) = child.take() {
            std::thread::spawn(move || child.wait());
          }
        }
      }
    }
  }
}
