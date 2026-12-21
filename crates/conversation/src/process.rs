//! The assistant's process: lines written to it, events read from it.

use crate::{parse, Event};
use futures::channel::mpsc::{unbounded, UnboundedReceiver};
use std::{
  io::{BufRead as _, BufReader, Read as _, Write as _},
  path::PathBuf,
  process::{Child, ChildStdin, Command, Stdio},
};

/// What the login shell runs.
const LAUNCH: &str = include_str!("../scripts/launch.sh");

/// How much of the error output is kept to explain an early end.
const ERROR_LIMIT: u64 = 16_000;

/// How to start an assistant.
#[derive(Clone, Debug)]
pub struct Start {
  /// The program and its arguments, as `login_shell` or a wrapper of it gives them.
  pub program: (String, Vec<String>),
  pub folder: PathBuf,
  pub environment: Vec<(String, String)>,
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

/// A running assistant. Dropping it ends the process.
pub struct Process {
  child: Child,
  input: ChildStdin,
}

impl Process {
  /// Starts the assistant and reads it on a thread of its own until it ends.
  pub fn start(start: &Start) -> Result<(Self, UnboundedReceiver<Event>), String> {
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
        for event in parse(&line) {
          if sender.unbounded_send(event).is_err() {
            return;
          }
        }
      }
      let _ = sender.unbounded_send(Event::Closed(said.join().unwrap_or_default().trim().to_string()));
    });
    Ok((Self { child, input }, receiver))
  }

  /// Writes one line to the assistant.
  pub fn send(&mut self, line: &str) -> Result<(), String> {
    writeln!(self.input, "{line}").and_then(|()| self.input.flush()).map_err(|error| error.to_string())
  }
}

impl Drop for Process {
  fn drop(&mut self) {
    let _ = self.child.kill();
    let _ = self.child.wait();
  }
}
