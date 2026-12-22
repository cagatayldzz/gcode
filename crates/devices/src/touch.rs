//! Touches for an iOS simulator. `simctl` cannot send them, so they go through AXe (<https://github.com/cameroncooke/AXe>), a program
//! of its own that the user installs; without it the screen is only shown. AXe takes one input command at a time, so one `serve`
//! session stays open for a device and the touches wait their turn in it.

use super::check_id;
use std::{
  io::{BufRead as _, BufReader, Write as _},
  path::{Path, PathBuf},
  process::{Child, ChildStdin, Command, Stdio},
  sync::{
    mpsc::{channel, Receiver},
    Arc, Mutex,
  },
  time::Duration,
};

/// How long one command may take to be answered, the start of a session included.
const SHORT: Duration = Duration::from_secs(20);

/// The AXe program of this machine.
#[derive(Clone, Debug)]
pub struct Axe {
  program: PathBuf,
  /// The open session, shared by every copy, so that two touches never run at once.
  session: Arc<Mutex<Option<Session>>>,
}

/// A running `axe serve` for one device.
#[derive(Debug)]
struct Session {
  id: String,
  child: Option<Child>,
  input: ChildStdin,
  /// The lines the program answers, one for each command.
  replies: Receiver<String>,
}

impl Drop for Session {
  /// Stops the program.
  fn drop(&mut self) {
    if let Some(child) = self.child.take() {
      super::stop_in_background(child);
    }
  }
}

impl Session {
  /// Starts a session and waits until it says it is ready.
  fn start(program: &Path, id: &str) -> Result<Session, String> {
    let mut child = Command::new(program)
      .args(["serve", "--udid", id])
      .stdin(Stdio::piped())
      .stdout(Stdio::piped())
      .stderr(Stdio::null())
      .spawn()
      .map_err(|error| format!("Could not start AXe: {error}"))?;
    let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else { return Err("Could not talk to AXe.".into()) };
    // The answers are read on a thread of their own, so that waiting for one can give up.
    let (sender, replies) = channel();
    std::thread::spawn(move || {
      for line in BufReader::new(output).lines().map_while(Result::ok) {
        if sender.send(line).is_err() {
          break;
        }
      }
    });
    let session = Session { id: id.to_owned(), child: Some(child), input, replies };
    session.replies.recv_timeout(SHORT).map_err(|_| "AXe did not get ready. Is the simulator running?".to_owned())?;
    Ok(session)
  }

  /// Sends one command and reads its answer.
  fn ask(&mut self, command: &str) -> Result<String, String> {
    writeln!(self.input, "{command}").and_then(|()| self.input.flush()).map_err(|error| format!("AXe stopped: {error}"))?;
    self.replies.recv_timeout(SHORT).map_err(|_| "AXe did not answer.".to_owned())
  }
}

impl Axe {
  /// AXe where Homebrew or the shell's `PATH` has it; `None` while it is not installed.
  pub fn find() -> Option<Axe> {
    // An app started from the Dock does not inherit the shell's PATH, so the usual install folders are looked at as well.
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
      .chain(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from))
      .map(|folder| folder.join("axe"))
      .find(|program| program.is_file())
      .map(Axe::with_program)
  }

  /// AXe run as `program`; tests give a stand-in.
  pub fn with_program(program: impl Into<PathBuf>) -> Self {
    Self { program: program.into(), session: Arc::default() }
  }

  /// Where the program is.
  pub fn program(&self) -> &Path {
    &self.program
  }

  /// The size of the device's screen in points and the pixels in a point.
  pub fn screen(&self, id: &str) -> Option<(u32, u32, f32)> {
    check_id(id).ok()?;
    let invocation =
      ws_process::Invocation::new(self.program.to_string_lossy().into_owned()).args(["--output", "json", "displays", "--udid", id]).timeout(SHORT);
    let output = ws_process::run(&invocation, None).ok()?;
    let answer: serde_json::Value = serde_json::from_str(&output.stdout).ok()?;
    let screen = &answer["data"]["result"]["activeScreen"];
    let length = |name: &str| screen[name].as_u64().and_then(|value| u32::try_from(value).ok()).filter(|value| (1..=4_000).contains(value));
    Some((length("width")?, length("height")?, screen["scale"].as_f64().filter(|scale| (1. ..=4.).contains(scale))? as f32))
  }

  /// Runs one command on a device, in the open session; a session that broke is replaced at the next command.
  fn run(&self, id: &str, command: &str, doing: &str) -> Result<(), String> {
    check_id(id)?;
    let mut held = self.session.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if held.as_ref().is_none_or(|session| session.id != id) {
      *held = Some(Session::start(&self.program, id).map_err(|error| format!("{doing}: {error}"))?);
    }
    let answer = held.as_mut().map(|session| session.ask(command));
    match answer {
      Some(Ok(line)) => reply(&line).map_err(|error| format!("{doing}: {error}")),
      Some(Err(error)) => {
        *held = None;
        Err(format!("{doing}: {error}"))
      }
      None => Ok(()),
    }
  }

  /// Touches one point, in the device's points.
  pub fn tap(&self, id: &str, x: u32, y: u32) -> Result<(), String> {
    self.run(id, &format!("tap -x {x} -y {y}"), "Could not touch the device")
  }

  /// Keeps a finger on one point for `millis` milliseconds.
  pub fn hold(&self, id: &str, x: u32, y: u32, millis: u64) -> Result<(), String> {
    let seconds = millis as f64 / 1000.;
    self.run(id, &format!("touch -x {x} -y {y} --down --up --delay {seconds:.2}"), "Could not touch the device")
  }

  /// Drags from one point to another over `millis` milliseconds, in the device's points.
  pub fn swipe(&self, id: &str, from: (u32, u32), to: (u32, u32), millis: u64) -> Result<(), String> {
    let seconds = millis as f64 / 1000.;
    let command = format!("swipe --start-x {} --start-y {} --end-x {} --end-y {} --duration {seconds:.2}", from.0, from.1, to.0, to.1);
    self.run(id, &command, "Could not swipe on the device")
  }

  /// Presses the home button.
  pub fn home(&self, id: &str) -> Result<(), String> {
    self.run(id, "button home", "Could not press Home")
  }
}

/// What one answer line of a session says: fine, or why not.
fn reply(line: &str) -> Result<(), String> {
  let answer: serde_json::Value = serde_json::from_str(line).map_err(|_| line.to_owned())?;
  if answer["didError"].as_bool() == Some(false) {
    return Ok(());
  }
  Err(answer["error"].as_str().map_or_else(|| line.to_owned(), str::to_owned))
}
