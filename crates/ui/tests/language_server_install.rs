//! The job that installs a language server: how a command that fails or a missing installer is reported.

#![cfg(unix)]

use ws_extensions::{Task as _, TaskIo};
use ws_language::Adapter;
use ws_ui::language_server_install::InstallServer;

/// Keeps what the job wrote and says whether to stop it.
#[derive(Default)]
struct Recorded {
  lines: Vec<String>,
  cancelled: bool,
}

impl TaskIo for Recorded {
  /// Keep a line of the installer.
  fn log(&mut self, line: &str) {
    self.lines.push(line.to_owned());
  }

  /// The bar is not looked at here.
  fn progress(&mut self, _: Option<f32>, _: &str) {}

  /// The job asks nothing.
  fn review(&mut self, _: &str, _: &str) -> bool {
    false
  }

  /// Whether the test stops the job.
  fn cancelled(&self) -> bool {
    self.cancelled
  }
}

/// Run the job for an adapter whose install command is `command`.
fn run(command: &'static str, io: &mut Recorded) -> Result<(), String> {
  // The job keeps a reference for as long as the program runs.
  let adapter = Box::leak(Box::new(Adapter { family: "none", label: "None", programs: &[], install: command }));
  InstallServer::new(adapter, "/bin/sh".into()).run(io)
}

#[test]
fn a_failing_installer_reports_its_last_line() {
  let mut io = Recorded::default();
  let error = run("echo first; echo broken >&2; exit 3", &mut io).unwrap_err();
  assert!(error.contains("broken"), "{error}");
  assert!(io.lines.iter().any(|line| line == "first"), "{:?}", io.lines);
}

#[test]
fn a_missing_installer_is_named() {
  let error = run("no-such-installer-program install", &mut Recorded::default()).unwrap_err();
  assert!(error.starts_with("no-such-installer-program was not found"), "{error}");
}

#[test]
fn a_command_that_installs_nothing_is_not_a_success() {
  let error = run("true", &mut Recorded::default()).unwrap_err();
  assert!(error.contains("not found"), "{error}");
}

#[test]
fn a_silent_installer_can_be_cancelled() {
  let started = std::time::Instant::now();
  run("sleep 30", &mut Recorded { cancelled: true, ..Recorded::default() }).unwrap_err();
  assert!(started.elapsed() < std::time::Duration::from_secs(10));
}
