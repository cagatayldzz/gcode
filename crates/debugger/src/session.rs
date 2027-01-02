//! One debugging session with an adapter. A worker thread owns the adapter and the order of the protocol's requests; the owner
//! sends [`Command`]s and receives [`Event`]s, so it never waits.

use crate::{
  breakpoints::Breakpoints,
  launch::Launch,
  protocol::{read_message, write_message},
};
use futures::channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use serde_json::{json, Value};
use std::{
  collections::{BTreeMap, HashMap},
  io::{self, BufRead, BufReader},
  path::{Path, PathBuf},
  process::{Child, ChildStdin, Stdio},
  sync::{mpsc, Arc, Mutex},
  time::{Duration, Instant},
};

/// How long an adapter may take from its start until it asks for the breakpoints.
const START_TIMEOUT: Duration = Duration::from_secs(60);

/// How long an adapter may take to end the program when asked to stop.
const STOP_TIMEOUT: Duration = Duration::from_secs(2);

/// The most frames of a call stack that are asked for.
const MAX_FRAMES: usize = 100;

/// The most entries of one scope or structure that are kept.
const MAX_VARIABLES: usize = 200;

/// How much of the adapter's error output is kept to say why it stopped.
const MAX_STDERR: usize = 2048;

/// What the owner asks of a running session.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
  Continue,
  StepOver,
  StepInto,
  StepOut,
  Pause,
  /// Show the scopes of a frame of the current stop.
  SelectFrame(i64),
  /// Read what is inside a scope or a structured variable.
  Expand(i64),
  /// Replace the breakpoints.
  SetBreakpoints(Breakpoints),
  /// End the program and the adapter.
  Stop,
}

/// One entry of the call stack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
  pub id: i64,
  pub name: String,
  /// The source file, when the frame has one.
  pub path: Option<PathBuf>,
  /// The line, counted from 0.
  pub line: u32,
}

/// A group of variables of a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
  pub name: String,
  pub reference: i64,
  /// Reading it is slow, so it is read only when the user opens it.
  pub expensive: bool,
}

/// A variable with its value as the adapter writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variable {
  pub name: String,
  pub value: String,
  /// Not zero when the variable has parts that [`Command::Expand`] reads.
  pub reference: i64,
}

/// What happened in a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
  /// The program stopped; the frames are innermost first.
  Stopped { reason: String, frames: Vec<Frame> },
  /// The program runs again, so frames and variables no longer hold.
  Running,
  /// The groups of variables of a frame.
  Scopes { frame: i64, scopes: Vec<Scope> },
  /// What is inside a scope or a structured variable.
  Variables { reference: i64, variables: Vec<Variable> },
  /// Text the program or the adapter wrote.
  Output(String),
  /// The session is over. `error` says why when it did not end with the program.
  Ended { exit_code: Option<i64>, error: Option<String> },
}

/// What the worker thread waits for.
enum Input {
  Command(Command),
  Message(Value),
  /// The adapter closed its output.
  Closed,
}

/// The request a response answers. The number ties it to one stop, so a late answer about an earlier one is dropped.
enum Pending {
  Initialize,
  Launch,
  Stack(u64),
  Scopes(u64, i64),
  Variables(u64, i64),
  Threads,
  Disconnect,
  Other,
}

/// A handle to a running session. Dropping it stops the program.
pub struct Session {
  input: mpsc::Sender<Input>,
}

impl Session {
  /// Starts the adapter and begins the launch with these breakpoints. Events arrive until [`Event::Ended`].
  pub fn start(launch: &Launch, breakpoints: Breakpoints) -> io::Result<(Self, UnboundedReceiver<Event>)> {
    let mut command = std::process::Command::new(&launch.program);
    command.args(&launch.args).current_dir(&launch.cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    ws_process::own_group(&mut command);
    // The adapter is spoken to through pipes and shows no console window.
    ws_process::hide_console(&mut command);
    let mut child = command.spawn()?;
    let missing = || io::Error::new(io::ErrorKind::BrokenPipe, "the debug adapter has no pipes");
    let stdin = child.stdin.take().ok_or_else(missing)?;
    let stdout = child.stdout.take().ok_or_else(missing)?;
    let stderr = child.stderr.take().ok_or_else(missing)?;
    let (input, inputs) = mpsc::channel();
    let (events, receiver) = unbounded();
    // The error output is read to its end, so the adapter never blocks on a full pipe; only its beginning is kept.
    let kept = Arc::new(Mutex::new(String::new()));
    let collected = kept.clone();
    std::thread::Builder::new().name("dap-stderr".into()).spawn(move || {
      let mut reader = BufReader::new(stderr);
      let mut line = String::new();
      while reader.read_line(&mut line).is_ok_and(|read| read > 0) {
        if let Ok(mut kept) = collected.lock() {
          if kept.len() < MAX_STDERR {
            kept.push_str(&line);
          }
        }
        line.clear();
      }
    })?;
    let messages = input.clone();
    std::thread::Builder::new().name("dap-reader".into()).spawn(move || {
      let mut reader = BufReader::new(stdout);
      while let Some(message) = read_message(&mut reader) {
        if messages.send(Input::Message(message)).is_err() {
          return;
        }
      }
      let _ = messages.send(Input::Closed);
    })?;
    let mut worker = Worker {
      child,
      stdin,
      events,
      stderr: kept,
      launch: launch.arguments.clone(),
      adapter_id: launch.adapter_id,
      breakpoints,
      sent: BTreeMap::new(),
      pending: HashMap::new(),
      seq: 0,
      epoch: 0,
      thread: None,
      reason: String::new(),
      configured: false,
      configuration_done: false,
      stopping: None,
      exit_code: None,
      over: false,
    };
    std::thread::Builder::new().name("dap-session".into()).spawn(move || worker.run(inputs))?;
    Ok((Self { input }, receiver))
  }

  /// Hands a command to the session; one that already ended ignores it.
  pub fn send(&self, command: Command) {
    let _ = self.input.send(Input::Command(command));
  }
}

impl Drop for Session {
  /// Ends the program with its owner.
  fn drop(&mut self) {
    self.send(Command::Stop);
  }
}

/// The state of the session, owned by its thread.
struct Worker {
  child: Child,
  stdin: ChildStdin,
  events: UnboundedSender<Event>,
  stderr: Arc<Mutex<String>>,
  launch: Value,
  adapter_id: &'static str,
  breakpoints: Breakpoints,
  /// The lines last sent for each file, to send only what changed.
  sent: BTreeMap<PathBuf, Vec<u32>>,
  pending: HashMap<i64, Pending>,
  seq: i64,
  /// Counts stops and resumes.
  epoch: u64,
  /// The thread that stopped last, which stepping applies to.
  thread: Option<i64>,
  /// Why the program stopped, reported with its call stack.
  reason: String,
  /// The adapter asked for the configuration, so breakpoint changes are sent from now on.
  configured: bool,
  /// The adapter takes `configurationDone`.
  configuration_done: bool,
  /// When a requested stop gives up waiting.
  stopping: Option<Instant>,
  exit_code: Option<i64>,
  over: bool,
}

impl Worker {
  /// Serves commands and messages until the session is over, then ends the adapter.
  fn run(&mut self, inputs: mpsc::Receiver<Input>) {
    let started = Instant::now();
    let adapter = self.adapter_id;
    self.request(
      "initialize",
      json!({ "adapterID": adapter, "pathFormat": "path", "linesStartAt1": true, "columnsStartAt1": true, "supportsRunInTerminalRequest": false }),
      Pending::Initialize,
    );
    while !self.over {
      match inputs.recv_timeout(Duration::from_millis(100)) {
        Ok(Input::Command(command)) => self.command(command),
        Ok(Input::Message(message)) => self.message(message),
        Ok(Input::Closed) | Err(mpsc::RecvTimeoutError::Disconnected) => self.closed(),
        Err(mpsc::RecvTimeoutError::Timeout) => {}
      }
      if self.stopping.is_some_and(|deadline| Instant::now() >= deadline) {
        self.end(None);
      }
      if !self.configured && self.stopping.is_none() && started.elapsed() >= START_TIMEOUT {
        self.end(Some("The debug adapter did not start the program in time.".into()));
      }
    }
    let _ = self.child.kill();
    let _ = self.child.wait();
  }

  /// Reports the end once.
  fn end(&mut self, error: Option<String>) {
    if !self.over {
      self.over = true;
      let _ = self.events.unbounded_send(Event::Ended { exit_code: self.exit_code, error });
    }
  }

  /// The adapter went away: expected after a stop, otherwise explained by what it wrote to its error output.
  fn closed(&mut self) {
    if self.over || self.stopping.is_some() {
      return self.end(None);
    }
    // The error output is read on its own thread, which is given a moment to finish.
    std::thread::sleep(Duration::from_millis(100));
    let detail = self.stderr.lock().map(|kept| kept.clone()).unwrap_or_default();
    let line = detail.lines().rev().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    let line: String = line.chars().take(300).collect();
    self.end(Some(if line.is_empty() { "The debug adapter stopped.".into() } else { format!("The debug adapter stopped: {line}") }));
  }

  /// Writes a message; a broken pipe ends the session.
  fn write(&mut self, message: Value) {
    if write_message(&mut self.stdin, &message).is_err() {
      self.closed();
    }
  }

  /// Sends a request and remembers what its response is for.
  fn request(&mut self, command: &str, arguments: Value, pending: Pending) {
    self.seq += 1;
    self.pending.insert(self.seq, pending);
    self.write(json!({ "seq": self.seq, "type": "request", "command": command, "arguments": arguments }));
  }

  /// Carries out a command of the owner.
  fn command(&mut self, command: Command) {
    match command {
      Command::Continue => self.resume("continue"),
      Command::StepOver => self.resume("next"),
      Command::StepInto => self.resume("stepIn"),
      Command::StepOut => self.resume("stepOut"),
      Command::Pause => {
        if self.configured && self.thread.is_none() {
          self.request("threads", json!({}), Pending::Threads);
        }
      }
      Command::SelectFrame(frame) => self.request("scopes", json!({ "frameId": frame }), Pending::Scopes(self.epoch, frame)),
      Command::Expand(reference) => {
        self.request("variables", json!({ "variablesReference": reference, "count": MAX_VARIABLES }), Pending::Variables(self.epoch, reference))
      }
      Command::SetBreakpoints(breakpoints) => {
        self.breakpoints = breakpoints;
        if self.configured {
          self.send_breakpoints();
        }
      }
      Command::Stop => {
        if self.stopping.is_none() {
          self.stopping = Some(Instant::now() + STOP_TIMEOUT);
          self.request("disconnect", json!({ "terminateDebuggee": true }), Pending::Disconnect);
        }
      }
    }
  }

  /// Lets the stopped program go on; a running one cannot be resumed.
  fn resume(&mut self, request: &str) {
    let Some(thread) = self.thread.take() else { return };
    self.epoch += 1;
    let _ = self.events.unbounded_send(Event::Running);
    self.request(request, json!({ "threadId": thread }), Pending::Other);
  }

  /// Sends the files whose breakpoints changed, including those that lost their last one.
  fn send_breakpoints(&mut self) {
    let now: BTreeMap<PathBuf, Vec<u32>> =
      self.breakpoints.files().map(|(path, lines)| (path.to_path_buf(), lines.iter().copied().collect())).collect();
    let cleared: Vec<PathBuf> = self.sent.keys().filter(|path| !now.contains_key(*path)).cloned().collect();
    for path in cleared {
      self.set_file_breakpoints(&path, &[]);
    }
    for (path, lines) in &now {
      if self.sent.get(path) != Some(lines) {
        self.set_file_breakpoints(path, lines);
      }
    }
    self.sent = now;
  }

  /// Replaces the breakpoints of one file, with the protocol's lines counted from 1.
  fn set_file_breakpoints(&mut self, path: &Path, lines: &[u32]) {
    let breakpoints: Vec<Value> = lines.iter().map(|line| json!({ "line": line + 1 })).collect();
    self.request("setBreakpoints", json!({ "source": { "path": path }, "breakpoints": breakpoints }), Pending::Other);
  }

  /// Routes a message of the adapter.
  fn message(&mut self, message: Value) {
    match message["type"].as_str() {
      Some("response") => self.response(&message),
      Some("event") => self.event(&message),
      // Requests of the adapter (running in a terminal, child sessions) are not offered.
      Some("request") => {
        self.seq += 1;
        self.write(json!({ "seq": self.seq, "type": "response", "request_seq": message["seq"], "command": message["command"], "success": false }));
      }
      _ => {}
    }
  }

  /// Continues the sequence a response belongs to.
  fn response(&mut self, message: &Value) {
    let Some(pending) = message["request_seq"].as_i64().and_then(|seq| self.pending.remove(&seq)) else { return };
    let success = message["success"] == true;
    let body = &message["body"];
    match pending {
      Pending::Initialize if success => {
        self.configuration_done = body["supportsConfigurationDoneRequest"] == true;
        let arguments = self.launch.clone();
        self.request("launch", arguments, Pending::Launch);
      }
      Pending::Initialize | Pending::Launch if !success => {
        let text = body.pointer("/error/format").and_then(Value::as_str).or_else(|| message["message"].as_str());
        let error = format!("Could not start debugging: {}", text.unwrap_or("the debug adapter refused the request."));
        self.end(Some(error));
      }
      Pending::Stack(epoch) if epoch == self.epoch => {
        let frames: Vec<Frame> = body["stackFrames"].as_array().into_iter().flatten().take(MAX_FRAMES).filter_map(frame).collect();
        let first = frames.first().map(|frame| frame.id);
        let _ = self.events.unbounded_send(Event::Stopped { reason: self.reason.clone(), frames });
        if let Some(frame) = first {
          self.request("scopes", json!({ "frameId": frame }), Pending::Scopes(self.epoch, frame));
        }
      }
      Pending::Scopes(epoch, frame) if success && epoch == self.epoch => {
        let scopes = body["scopes"].as_array().into_iter().flatten().filter_map(scope).collect();
        let _ = self.events.unbounded_send(Event::Scopes { frame, scopes });
      }
      Pending::Variables(epoch, reference) if success && epoch == self.epoch => {
        let variables = body["variables"].as_array().into_iter().flatten().take(MAX_VARIABLES).filter_map(variable).collect();
        let _ = self.events.unbounded_send(Event::Variables { reference, variables });
      }
      Pending::Threads if success => {
        if let Some(thread) = body.pointer("/threads/0/id").and_then(Value::as_i64) {
          self.request("pause", json!({ "threadId": thread }), Pending::Other);
        }
      }
      Pending::Disconnect => self.end(None),
      _ => {}
    }
  }

  /// Handles something the adapter reports on its own.
  fn event(&mut self, message: &Value) {
    let body = &message["body"];
    match message["event"].as_str() {
      Some("initialized") => {
        self.configured = true;
        self.send_breakpoints();
        if self.configuration_done {
          self.request("configurationDone", json!({}), Pending::Other);
        }
      }
      Some("stopped") => {
        self.epoch += 1;
        self.thread = body["threadId"].as_i64();
        self.reason = body["description"].as_str().or_else(|| body["reason"].as_str()).unwrap_or("stopped").to_string();
        match self.thread {
          Some(thread) => self.request("stackTrace", json!({ "threadId": thread, "levels": MAX_FRAMES }), Pending::Stack(self.epoch)),
          // Without a thread there is nothing to show but the fact.
          None => {
            let _ = self.events.unbounded_send(Event::Stopped { reason: self.reason.clone(), frames: Vec::new() });
          }
        }
      }
      Some("continued") => {
        if self.thread.take().is_some() {
          self.epoch += 1;
          let _ = self.events.unbounded_send(Event::Running);
        }
      }
      Some("output") if body["category"] != "telemetry" => {
        if let Some(text) = body["output"].as_str() {
          let _ = self.events.unbounded_send(Event::Output(text.to_string()));
        }
      }
      Some("exited") => self.exit_code = body["exitCode"].as_i64(),
      // The program is over; the adapter is told to leave.
      Some("terminated") => self.command(Command::Stop),
      _ => {}
    }
  }
}

/// One frame of a `stackTrace` answer.
fn frame(frame: &Value) -> Option<Frame> {
  Some(Frame {
    id: frame["id"].as_i64()?,
    name: frame["name"].as_str()?.to_string(),
    path: frame.pointer("/source/path").and_then(Value::as_str).map(PathBuf::from),
    line: u32::try_from(frame["line"].as_u64().unwrap_or(1)).unwrap_or(1).saturating_sub(1),
  })
}

/// One scope of a `scopes` answer.
fn scope(scope: &Value) -> Option<Scope> {
  Some(Scope { name: scope["name"].as_str()?.to_string(), reference: scope["variablesReference"].as_i64()?, expensive: scope["expensive"] == true })
}

/// One entry of a `variables` answer, with a long value cut short.
fn variable(variable: &Value) -> Option<Variable> {
  Some(Variable {
    name: variable["name"].as_str()?.to_string(),
    value: variable["value"].as_str().unwrap_or_default().chars().take(500).collect(),
    reference: variable["variablesReference"].as_i64().unwrap_or(0),
  })
}
