//! The dialog job that installs AXe, the program that sends touches to an iOS simulator, with Homebrew.

use crate::strings::{tr, trf};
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
    tr("touchSetupSetUpTouchForSimulators").into()
  }

  /// What agreeing to the job means.
  fn intro(&self) -> String {
    tr("touchSetupApplesSimulatorToolCannotSendClicks").into()
  }

  /// The page of the program, to read before agreeing.
  fn terms(&self) -> Option<(String, String)> {
    Some((tr("touchSetupReadAboutAxe").into(), "https://github.com/cameroncooke/AXe".into()))
  }

  /// What happens, in order.
  fn steps(&self) -> Vec<(String, String)> {
    vec![
      ("Homebrew".to_owned(), tr("touchSetupLooksForThePackageManagerThat").to_owned()),
      (tr("touchSetupInstallAxe").to_owned(), trf("touchSetupRunsBrewInstallFormula", &[&FORMULA])),
    ]
  }

  /// Runs Homebrew and passes on what it writes.
  fn run(&self, io: &mut dyn TaskIo) -> Result<(), String> {
    io.step(0);
    let brew = brew().ok_or(tr("touchSetupHomebrewWasNotFoundInstallIt"))?;
    io.step(1);
    io.progress(None, tr("touchSetupInstalling"));
    // The two streams are read as one, in the order they were written.
    let (reader, writer) = std::io::pipe().map_err(|error| trf("touchSetupCouldNotStartHomebrewError", &[&error]))?;
    let errors = writer.try_clone().map_err(|error| trf("touchSetupCouldNotStartHomebrewError", &[&error]))?;
    let mut child = Command::new(brew)
      .args(["install", FORMULA])
      .stdin(Stdio::null())
      .stdout(writer)
      .stderr(errors)
      .spawn()
      .map_err(|error| trf("touchSetupCouldNotStartHomebrewError", &[&error]))?;
    let mut last = String::new();
    for line in BufReader::new(reader).lines().map_while(Result::ok) {
      if io.cancelled() {
        let _ = child.kill();
        let _ = child.wait();
        return Err(tr("commonSetupCancelled").into());
      }
      if !line.trim().is_empty() {
        io.log(line.trim());
        last = line.trim().to_owned();
      }
    }
    let status = child.wait().map_err(|error| trf("touchSetupCouldNotCheckHomebrewError", &[&error]))?;
    if status.success() {
      io.progress(Some(100.), tr("touchSetupInstalled"));
      Ok(())
    } else {
      Err(trf("touchSetupHomebrewCouldNotInstallAxeLast", &[&last]))
    }
  }
}
