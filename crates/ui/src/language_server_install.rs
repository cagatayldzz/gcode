//! The dialog job that installs a language server with the install command of its family, after the user agreed to it.

use crate::strings::{tr, trf};
use std::{
  io::{BufRead as _, BufReader},
  process::{Command, Stdio},
  sync::mpsc,
  thread,
  time::{Duration, Instant},
};
use ws_extensions::{Task, TaskIo};
use ws_language::{Adapter, ServerSettings};
use ws_process::{own_group, CancelToken};
use ws_terminal::project_scripts::Script;

/// How often a running installer is checked for its end and for a stop request.
const POLL: Duration = Duration::from_millis(100);

/// How long output is still read after the installer ended, since a helper it left behind may keep the pipe open.
const PIPE_GRACE: Duration = Duration::from_millis(500);

/// The exit code a shell gives for a program that does not exist.
const NOT_FOUND: i32 = 127;

/// Installing the language server of one family.
pub struct InstallServer {
  adapter: &'static Adapter,
  /// The shell whose startup files give the installer the same `PATH` as a terminal.
  shell: String,
}

// Building.
impl InstallServer {
  /// Install the server of `adapter`, running its command through `shell`.
  pub fn new(adapter: &'static Adapter, shell: String) -> Self {
    Self { adapter, shell }
  }

  /// The program the install command starts with, named when it is missing.
  fn installer(&self) -> &'static str {
    self.adapter.install.split_whitespace().next().unwrap_or_default()
  }

  /// Run the install command to its end, passing on every line it writes.
  fn install(&self, io: &mut dyn TaskIo) -> Result<(), String> {
    let failed = |error: std::io::Error| trf("lspInstallStartFailed", &[&error]);
    let (program, arguments) =
      Script::shell_command("language-server", self.adapter.family.to_owned(), self.adapter.install.to_owned()).invocation(self.shell.clone());
    // The two streams are read as one, in the order they were written.
    let (reader, writer) = std::io::pipe().map_err(failed)?;
    let mut command = Command::new(program);
    command.args(arguments).stdin(Stdio::null()).stdout(writer.try_clone().map_err(failed)?).stderr(writer);
    // Its own group lets a stop reach what the installer started.
    own_group(&mut command);
    // The installer's output is shown by the app, not in a console window.
    ws_process::hide_console(&mut command);
    let mut child = command.spawn().map_err(failed)?;
    // The command still holds the writing ends, and the reading never ends while they are open.
    drop(command);
    let cancel = CancelToken::default();
    let _watch = cancel.watch(child.id());
    // Lines arrive over a channel, so that a silent installer can still be stopped.
    let (sender, lines) = mpsc::channel();
    thread::spawn(move || {
      for line in BufReader::new(reader).lines().map_while(Result::ok) {
        if sender.send(line).is_err() {
          break;
        }
      }
    });
    let mut last = String::new();
    let mut ended = None;
    loop {
      if io.cancelled() {
        cancel.cancel();
        // Give the group its chance to end before the program itself is killed.
        thread::sleep(POLL * 2);
        let _ = child.kill();
        let _ = child.wait();
        return Err(tr("commonSetupCancelled").into());
      }
      match lines.recv_timeout(POLL) {
        Ok(line) if !line.trim().is_empty() => {
          io.log(line.trim());
          last = line.trim().to_owned();
        }
        Ok(_) => {}
        Err(mpsc::RecvTimeoutError::Disconnected) => break,
        Err(mpsc::RecvTimeoutError::Timeout) => {}
      }
      if ended.is_none() && child.try_wait().map_err(failed)?.is_some() {
        ended = Some(Instant::now());
      }
      if ended.is_some_and(|at| at.elapsed() >= PIPE_GRACE) {
        break;
      }
    }
    let status = child.wait().map_err(failed)?;
    match status.code() {
      _ if status.success() => Ok(()),
      Some(NOT_FOUND) => Err(trf("lspInstallerMissing", &[&self.installer()])),
      _ => Err(trf("lspInstallFailed", &[&last])),
    }
  }
}

impl Task for InstallServer {
  /// The title of the dialog.
  fn title(&self) -> String {
    trf("lspInstallTitle", &[&self.adapter.label])
  }

  /// The exact command that agreeing runs.
  fn intro(&self) -> String {
    trf("lspInstallIntro", &[&self.adapter.install])
  }

  /// What happens, in order.
  fn steps(&self) -> Vec<(String, String)> {
    vec![(tr("lspInstallStep").to_owned(), self.adapter.install.to_owned()), (tr("lspCheckStep").to_owned(), tr("lspCheckStepDetail").to_owned())]
  }

  /// Install, then look for the server the same way the settings page does.
  fn run(&self, io: &mut dyn TaskIo) -> Result<(), String> {
    io.step(0);
    io.progress(None, "");
    self.install(io)?;
    io.step(1);
    ws_language::installed_program(self.adapter.family, &ServerSettings::default()).ok_or_else(|| tr("lspInstalledNotFound").to_owned())?;
    Ok(())
  }
}
