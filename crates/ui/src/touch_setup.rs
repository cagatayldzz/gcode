//! The dialog job that installs AXe, the program that sends touches to an iOS simulator, with Homebrew.

use std::{
  io::{BufRead as _, BufReader},
  path::PathBuf,
  process::{Command, Stdio},
};
use ws_extensions::{Task, TaskIo};

/// The formula of AXe in its author's tap.
const FORMULA: &str = "cameroncooke/axe/axe";

/// Installing AXe.
pub(crate) struct InstallAxe;

/// Homebrew where it installs itself, or on the `PATH`.
fn brew() -> Option<PathBuf> {
  let path = std::env::var_os("PATH").unwrap_or_default();
  std::env::split_paths(&path)
    .chain(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from))
    .map(|folder| folder.join("brew"))
    .find(|program| program.is_file())
}

impl Task for InstallAxe {
  /// The title of the dialog.
  fn title(&self) -> String {
    "Set up touch for simulators".into()
  }

  /// What agreeing to the job means.
  fn intro(&self) -> String {
    "Apple's simulator tool cannot send clicks. AXe can: it is an open source program (GPL-3.0) by Cameron Cooke, installed with \
     Homebrew."
      .into()
  }

  /// The page of the program, to read before agreeing.
  fn terms(&self) -> Option<(String, String)> {
    Some(("Read about AXe".into(), "https://github.com/cameroncooke/AXe".into()))
  }

  /// What happens, in order.
  fn steps(&self) -> Vec<(String, String)> {
    vec![
      ("Homebrew".to_owned(), "Looks for the package manager that installs it.".to_owned()),
      ("Install AXe".to_owned(), format!("Runs: brew install {FORMULA}")),
    ]
  }

  /// Runs Homebrew and passes on what it writes.
  fn run(&self, io: &mut dyn TaskIo) -> Result<(), String> {
    io.step(0);
    let brew = brew().ok_or("Homebrew was not found. Install it from https://brew.sh, then try again.")?;
    io.step(1);
    io.progress(None, "Installing…");
    // The two streams are read as one, in the order they were written.
    let (reader, writer) = std::io::pipe().map_err(|error| format!("Could not start Homebrew: {error}"))?;
    let errors = writer.try_clone().map_err(|error| format!("Could not start Homebrew: {error}"))?;
    let mut child = Command::new(brew)
      .args(["install", FORMULA])
      .stdin(Stdio::null())
      .stdout(writer)
      .stderr(errors)
      .spawn()
      .map_err(|error| format!("Could not start Homebrew: {error}"))?;
    let mut last = String::new();
    for line in BufReader::new(reader).lines().map_while(Result::ok) {
      if io.cancelled() {
        let _ = child.kill();
        let _ = child.wait();
        return Err("Setup cancelled.".into());
      }
      if !line.trim().is_empty() {
        io.log(line.trim());
        last = line.trim().to_owned();
      }
    }
    let status = child.wait().map_err(|error| format!("Could not check Homebrew: {error}"))?;
    if status.success() {
      io.progress(Some(100.), "Installed.");
      Ok(())
    } else {
      Err(format!("Homebrew could not install AXe: {last}"))
    }
  }
}
