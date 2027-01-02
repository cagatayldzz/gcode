//! The assistant's process: lines written to it, events read from it.

use crate::{
  event_queue,
  program::direct,
  queue::{EventSender, Handle},
  relay,
  watch::Watch,
  BackgroundTask, Event, Events, Protocol, Request, QUEUE_LIMIT,
};
use serde::{Deserialize, Serialize};
use std::{
  fs::File,
  io::{BufRead as _, BufReader, Read as _, Seek as _, SeekFrom, Write},
  path::{Path, PathBuf},
  process::{Child, Command, Stdio},
  sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc, Arc,
  },
  thread::JoinHandle,
  time::{Duration, Instant},
};

/// What the login shell runs.
const LAUNCH: &str = include_str!("../scripts/launch.sh");

/// How much of the error output is kept to explain an early end.
const ERROR_LIMIT: u64 = 16_000;

/// The most the buffer of a relayed line keeps between lines, so that one huge line does not stay in memory.
const LINE_BUFFER: usize = 64 * 1024;

/// The most bytes of lines that may wait to be written before the assistant counts as no longer reading. It bounds what a stuck
/// pipe or disk keeps in memory; one line is accepted whatever its size.
const OUTBOUND_LIMIT: usize = 8 * 1024 * 1024;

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
  /// The program and arguments that run `program` through the user's login shell. Windows has no such shell: the program is
  /// looked up on the PATH and run as it is.
  pub fn login_shell(program: &str, arguments: &[String]) -> (String, Vec<String>) {
    // Starting `/bin/sh` there fails before the assistant is ever looked for.
    if cfg!(windows) {
      return direct(program, std::env::var_os("PATH").as_deref().unwrap_or_default(), arguments);
    }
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
  /// What runs in the background, which the program only reports again when it changes.
  pub background: Vec<BackgroundTask>,
  /// Messages that wait for the turn to end.
  pub later: Vec<String>,
  /// Messages that were kept back for the user to send or discard.
  pub unsent: Vec<String>,
  /// The files the turn has to itself, and the tools that wait for theirs as request and file.
  pub held: Vec<PathBuf>,
  pub blocked: Vec<(String, PathBuf)>,
}

/// A running assistant. Dropping it ends the process, unless it was handed over.
pub struct Process {
  link: Link,
  /// Releases the reading thread when it waits for room in the queue.
  queue: Handle,
}

/// How the app reaches the assistant.
enum Link {
  /// Through pipes of a child of this process. The child is only taken out to collect it once the link is dropped.
  Direct { child: Option<Child>, input: Outbound },
  /// Through the files of a relay. `_owner` keeps the relay going for as long as this is held.
  Relayed { run: PathBuf, input: Outbound, _owner: File, relay: Option<Child>, released: Arc<AtomicBool>, handed_over: bool },
}

/// The lines on their way to the assistant. A thread of its own writes them in order, so that neither a program that is slow to
/// read nor a slow disk ever keeps the caller, which is the interface thread.
struct Outbound {
  /// `None` once nothing more is taken.
  lines: Option<mpsc::Sender<String>>,
  /// The bytes that were taken and are not written yet.
  waiting: Arc<AtomicUsize>,
  writer: Option<JoinHandle<()>>,
}

// Taking lines and seeing them written.
impl Outbound {
  /// Starts the thread that writes to `output`; a failed write is reported to `queue` and ends it.
  fn new(output: impl Write + Send + 'static, queue: Handle) -> Self {
    let (lines, taken) = mpsc::channel();
    let waiting = Arc::new(AtomicUsize::new(0));
    let left = waiting.clone();
    let writer = std::thread::spawn(move || write_lines(output, &taken, &left, &queue));
    Self { lines: Some(lines), waiting, writer: Some(writer) }
  }

  /// Puts a line behind those that wait. Fails once an earlier line could not be written, or when too much waits already.
  fn send(&self, line: &str) -> Result<(), String> {
    let refused = || "The assistant no longer reads its input.".to_string();
    let lines = self.lines.as_ref().filter(|_| self.waiting.load(Ordering::SeqCst) < OUTBOUND_LIMIT).ok_or_else(refused)?;
    self.waiting.fetch_add(line.len(), Ordering::SeqCst);
    lines.send(line.to_string()).map_err(|_| refused())
  }

  /// Returns once every line that was taken is written. Only for an output that cannot block for long, such as a file.
  fn finish(&mut self) {
    self.lines = None;
    if let Some(writer) = self.writer.take() {
      // A writer that panicked has nothing left to write.
      let _ = writer.join();
    }
  }
}

impl Process {
  /// Starts the assistant and reads it on a thread of its own until it ends.
  pub fn start(start: &Start) -> Result<(Self, Events), String> {
    match &start.relay {
      Some(relayed) => Self::start_relayed(start, relayed),
      None => Self::start_direct(start),
    }
  }

  /// Starts the assistant as a child that is read through its pipes.
  fn start_direct(start: &Start) -> Result<(Self, Events), String> {
    let mut command = Command::new(&start.program.0);
    // The assistant is read through its pipes and needs no window of its own.
    ws_process::hide_console(&mut command);
    let mut child = command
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
    let (sender, receiver) = event_queue(QUEUE_LIMIT);
    let (queue, unwritable) = (sender.handle(), sender.handle());
    // A full queue stops the reading, and a program that cannot write may stop reading too. Writing on a thread of its own keeps
    // the interface, which is what empties the queue, from waiting for the program then.
    let input = Outbound::new(input, unwritable);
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
        if !protocol.is_heartbeat(&line) && !sender.send(Event::Line(protocol.parse(&line), 0)) {
          return;
        }
      }
      sender.send(Event::Closed(said.join().unwrap_or_default().trim().to_string()));
    });
    Ok((Self { link: Link::Direct { child: Some(child), input }, queue }, receiver))
  }

  /// Starts the assistant behind a relay of its own.
  fn start_relayed(start: &Start, relayed: &Relayed) -> Result<(Self, Events), String> {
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
    // The relay hands its hidden console on to the assistant.
    ws_process::hide_console(&mut command);
    // A group of its own, so that what ends the app's group leaves the turn running.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let child = command.spawn().map_err(|error| error.to_string())?;
    Self::follow(run, owner, Some(child), 0, start.protocol)
  }

  /// Takes over the turn an earlier version of the app left running; `None` when there is none or another app has it.
  pub fn attach(folder: &Path, protocol: &'static dyn Protocol) -> Option<(Self, Events, Handoff)> {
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
  fn follow(run: PathBuf, owner: File, child: Option<Child>, position: u64, protocol: &'static dyn Protocol) -> Result<(Self, Events), String> {
    let input = relay::append(&run.join(relay::INPUT)).map_err(|error| error.to_string())?;
    let mut output = File::open(run.join(relay::OUTPUT)).map_err(|error| error.to_string())?;
    output.seek(SeekFrom::Start(position)).map_err(|error| error.to_string())?;
    let (sender, receiver) = event_queue(QUEUE_LIMIT);
    let (queue, unwritable) = (sender.handle(), sender.handle());
    // Appending may wait for the disk, so it happens on the writing thread.
    let input = Outbound::new(input, unwritable);
    let released = Arc::new(AtomicBool::new(false));
    let (stopped, folder) = (released.clone(), run.clone());
    std::thread::spawn(move || tail(&folder, output, position, &sender, &stopped, protocol));
    let link = Link::Relayed { run, input, _owner: owner, relay: child, released, handed_over: false };
    Ok((Self { link, queue }, receiver))
  }

  /// Leaves the turn running for the next version of the app. `handoff` says what was read of it; the run is filled in here. A direct
  /// process cannot be left, which the answer says.
  pub fn hand_over(mut self, mut handoff: Handoff) -> Result<(), String> {
    let Link::Relayed { run, input, handed_over, .. } = &mut self.link else { return Err("This assistant ends with the app.".into()) };
    // What was sent has to be in the file before the next version takes over, as this app may end right after.
    input.finish();
    let (Some(folder), Some(name)) = (run.parent(), run.file_name()) else { return Err("The run has no folder.".into()) };
    handoff.run = name.to_string_lossy().into_owned();
    let bytes = serde_json::to_vec(&handoff).map_err(|error| error.to_string())?;
    ws_storage::write_private(&folder.join(HANDOFF), &bytes).map_err(|error| error.to_string())?;
    *handed_over = true;
    Ok(())
  }

  /// The process the assistant runs under: the assistant itself, or its relay. `None` for a run taken over from an earlier version
  /// of the app, whose relay is not a child of this one.
  pub fn id(&self) -> Option<u32> {
    match &self.link {
      Link::Direct { child, .. } => child.as_ref().map(Child::id),
      Link::Relayed { relay, .. } => relay.as_ref().map(Child::id),
    }
  }

  /// The bytes of events that wait to be taken in.
  pub fn queued_bytes(&self) -> usize {
    self.queue.queued_bytes()
  }

  /// Writes one line to the assistant, without waiting for it to be written. A line that cannot be written is reported later,
  /// as [`Event::Unwritable`].
  pub fn send(&mut self, line: &str) -> Result<(), String> {
    match &mut self.link {
      Link::Direct { input, .. } | Link::Relayed { input, .. } => input.send(line),
    }
  }
}

/// Writes the lines of an assistant until it can no longer be written to, which is reported, or is let go.
fn write_lines(mut output: impl Write, lines: &mpsc::Receiver<String>, waiting: &AtomicUsize, queue: &Handle) {
  for line in lines {
    let length = line.len();
    // One write per line, so that a relay never takes a part for the whole.
    if let Err(error) = output.write_all(format!("{line}\n").as_bytes()).and_then(|()| output.flush()) {
      queue.report(Event::Unwritable(error.to_string()));
      return;
    }
    waiting.fetch_sub(length, Ordering::SeqCst);
  }
}

/// Sends the events of a relayed run, each line with the position behind it, until the run ends or nobody listens. While the queue
/// is full it reads nothing, and what the assistant writes waits in the file.
fn tail(run: &Path, output: File, mut position: u64, sender: &EventSender, released: &AtomicBool, protocol: &'static dyn Protocol) {
  let mut reader = BufReader::new(output);
  let mut line = Vec::new();
  let since = Instant::now();
  let mut ending = false;
  // Made before the first read, so that nothing is written unnoticed between a read and the wait that follows it.
  let mut watch = Watch::new(run, &[relay::OUTPUT], None);
  while !released.load(Ordering::SeqCst) && !sender.is_closed() {
    match reader.read_until(b'\n', &mut line) {
      Ok(0) | Err(_) => {
        // The end is looked for before the last read, so that nothing written just before it is missed.
        if ending {
          break;
        }
        ending = relay::ended(run, since);
        if !ending {
          watch.wait(Duration::MAX);
        }
      }
      // A line that is still being written is kept until its end arrives.
      Ok(_) if line.last() != Some(&b'\n') => watch.arrived(),
      Ok(_) => {
        watch.arrived();
        position += line.len() as u64;
        let text = String::from_utf8_lossy(&line);
        // A heartbeat is not passed on, or a stuck turn would look busy; the next line's position covers it.
        if !protocol.is_heartbeat(text.trim_end()) && !sender.send(Event::Line(protocol.parse(text.trim_end()), position)) {
          return;
        }
        line.clear();
        line.shrink_to(LINE_BUFFER);
      }
    }
  }
  if !released.load(Ordering::SeqCst) {
    let mut said = Vec::new();
    if let Ok(errors) = File::open(run.join(relay::ERRORS)) {
      let _ = errors.take(ERROR_LIMIT).read_to_end(&mut said);
    }
    sender.send(Event::Closed(String::from_utf8_lossy(&said).trim().to_string()));
  }
}

impl Drop for Process {
  /// Ends the assistant, except one that was handed over to the next version.
  fn drop(&mut self) {
    // First, so that a reading thread that waits for room ends too. What already waits can still be taken.
    self.queue.close();
    match &mut self.link {
      Link::Direct { child, .. } => {
        if let Some(mut child) = child.take() {
          let _ = child.kill();
          // Collected on another thread: a process may take a while to go, for example while it waits for a disk.
          std::thread::spawn(move || child.wait());
        }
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
