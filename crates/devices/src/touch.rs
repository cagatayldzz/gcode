//! Touches for an iOS simulator. `simctl` cannot send them, so they go through AXe (<https://github.com/cameroncooke/AXe>), a program
//! of its own that the user installs; without it the screen is only shown.

use super::check_id;
use std::{path::PathBuf, time::Duration};

/// How long one touch may take to be delivered.
const SHORT: Duration = Duration::from_secs(20);

/// The AXe program of this machine.
#[derive(Clone, Debug)]
pub struct Axe {
  program: PathBuf,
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
    Self { program: program.into() }
  }

  /// Where the program is.
  pub fn program(&self) -> &std::path::Path {
    &self.program
  }

  /// Runs one AXe command on a device.
  fn run(&self, id: &str, arguments: &[String], doing: &str) -> Result<(), String> {
    check_id(id)?;
    let invocation = ws_process::Invocation::new(self.program.to_string_lossy().into_owned())
      .args(arguments.iter().cloned().chain(["--udid".to_owned(), id.to_owned()]))
      .timeout(SHORT);
    match ws_process::run(&invocation, None) {
      Ok(output) if output.success => Ok(()),
      Ok(output) => Err(format!("{doing}: {}", output.stderr.trim())),
      Err(failure) => Err(format!("{doing}: {}", failure.detail())),
    }
  }

  /// Touches one point, in the device's points.
  pub fn tap(&self, id: &str, x: u32, y: u32) -> Result<(), String> {
    let words = ["tap", "-x", &x.to_string(), "-y", &y.to_string()].map(str::to_owned);
    self.run(id, &words, "Could not touch the device")
  }

  /// Drags from one point to another, in the device's points.
  pub fn swipe(&self, id: &str, from: (u32, u32), to: (u32, u32)) -> Result<(), String> {
    let words =
      ["swipe", "--start-x", &from.0.to_string(), "--start-y", &from.1.to_string(), "--end-x", &to.0.to_string(), "--end-y", &to.1.to_string()]
        .map(str::to_owned);
    self.run(id, &words, "Could not swipe on the device")
  }

  /// Presses the home button.
  pub fn home(&self, id: &str) -> Result<(), String> {
    self.run(id, &["button".to_owned(), "home".to_owned()], "Could not press Home")
  }
}
