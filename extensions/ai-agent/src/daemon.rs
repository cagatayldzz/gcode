//! Restarting the Codex app-server daemon: it can stay up for days and stop answering, and Codex then shows "Reconnecting to server…" or sits at
//! "Waiting for startup".

use std::{
  io::Read,
  path::{Path, PathBuf},
  process::{Command, Stdio},
  sync::Mutex,
  time::{Duration, Instant},
};

/// The `codex` programs to try, the one Codex manages for its daemon first, then the one on the `PATH`.
pub fn codex_candidates(home: Option<&Path>) -> Vec<PathBuf> {
  let managed = home.map(|home| home.join(".codex/packages/app-server-daemon/current/bin/codex"));
  managed.into_iter().chain([PathBuf::from("codex")]).collect()
}

/// What to tell the user when the restart ended with `status` and `stderr`.
pub fn describe_failure(code: Option<i32>, stderr: &str) -> String {
  let detail = stderr.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("no details").trim();
  // The message is shown to the user and can be copied into a report, so a credential in the program's output is hidden.
  let detail = ws_activity::redact_text(detail);
  let detail = detail.as_str();
  match code {
    Some(code) => format!("Could not restart the Codex daemon (exit code {code}): {detail}"),
    None => format!("Could not restart the Codex daemon: {detail}"),
  }
}

/// How long `daemon restart` may run before it counts as stuck. A healthy restart takes a few seconds.
const RESTART_TIMEOUT: Duration = Duration::from_secs(20);

/// How long the daemon has to answer the version probe before recovery starts.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// Shares one daemon check and recovery across simultaneous pane restarts.
static RECOVERY: Mutex<()> = Mutex::new(());

/// Matches the processes Codex manages for its daemon (the daemon, its code-mode host and any restart command stuck on it) and nothing else,
/// so Codex sessions running in terminals are left alone.
pub const DAEMON_PROCESS_PATTERN: &str = "app-server-daemon/.*(codex app-server|codex-code-mode-host)";

/// How a command ended.
pub enum Outcome {
  Finished { code: Option<i32>, stderr: String },
  TimedOut,
}

/// Runs `program` and kills it when it has not ended after `timeout`. Blocks, so call it off the interface thread.
pub fn run_with_timeout(program: &Path, args: &[&str], timeout: Duration) -> std::io::Result<Outcome> {
  let mut child = Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()?;
  let mut stderr = child.stderr.take();
  let reader = std::thread::spawn(move || {
    let mut text = String::new();
    if let Some(stderr) = stderr.as_mut() {
      let _ = stderr.read_to_string(&mut text);
    }
    text
  });
  let deadline = Instant::now() + timeout;
  loop {
    if let Some(status) = child.try_wait()? {
      return Ok(Outcome::Finished { code: status.code(), stderr: reader.join().unwrap_or_default() });
    }
    if Instant::now() >= deadline {
      let _ = child.kill();
      let _ = child.wait();
      return Ok(Outcome::TimedOut);
    }
    std::thread::sleep(Duration::from_millis(50));
  }
}

/// Stops the daemon's processes and removes the control socket they left behind, so the next start is clean. A stuck daemon ignores SIGTERM,
/// so the processes are killed outright.
fn clear_stuck_daemon(home: Option<&Path>) {
  let _ = Command::new("pkill").args(["-KILL", "-f", DAEMON_PROCESS_PATTERN]).stdout(Stdio::null()).stderr(Stdio::null()).status();
  if let Some(socket) = home.map(control_socket) {
    let _ = std::fs::remove_file(socket);
  }
  // Give the system a moment to reap the killed processes before the next start.
  std::thread::sleep(Duration::from_millis(500));
}

/// Run one daemon restart command with a deadline.
fn restart_once(program: &Path) -> std::io::Result<Outcome> {
  run_with_timeout(program, &["app-server", "daemon", "restart"], RESTART_TIMEOUT)
}

/// Returns the managed daemon's control socket path.
fn control_socket(home: &Path) -> PathBuf {
  home.join(".codex/app-server-control/app-server-control.sock")
}

/// Checks the registered daemon and returns whether it had to be restarted. Blocks off the interface thread.
pub fn recover_if_unresponsive(home: Option<&Path>) -> Result<bool, String> {
  // The daemon uses a symlink for its control socket. A dangling link still needs recovery, while a missing entry
  // usually means the daemon was never installed or was stopped.
  let Some(socket) = home.map(control_socket) else { return Ok(false) };
  match socket.symlink_metadata() {
    Ok(_) => {}
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
    Err(error) => return Err(format!("Could not check the Codex daemon: {error}")),
  }

  // Serialize probes and restarts so one pane cannot interrupt another pane's recovery.
  let _recovery = RECOVERY.lock().map_err(|_| "Could not check the Codex daemon: a previous recovery stopped unexpectedly.")?;
  for program in codex_candidates(home) {
    match run_with_timeout(&program, &["app-server", "daemon", "version"], PROBE_TIMEOUT) {
      Ok(Outcome::Finished { code: Some(0), .. }) => return Ok(false),
      Ok(_) => return restart_codex_daemon(&program, home).map(|()| true),
      Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
      Err(error) => return Err(format!("Could not run {}: {error}", program.display())),
    }
  }
  Err("Codex is not installed: the codex program was not found.".into())
}

/// Runs `codex app-server daemon restart` and retries after clearing stuck processes if the first restart fails.
fn restart_codex_daemon(program: &Path, home: Option<&Path>) -> Result<(), String> {
  let first = restart_once(program).map_err(|error| format!("Could not run {}: {error}", program.display()))?;
  if matches!(first, Outcome::Finished { code: Some(0), .. }) {
    return Ok(());
  }
  clear_stuck_daemon(home);
  match restart_once(program) {
    Ok(Outcome::Finished { code: Some(0), .. }) => Ok(()),
    Ok(Outcome::Finished { code, stderr }) => Err(describe_failure(code, &stderr)),
    Ok(Outcome::TimedOut) => Err("Could not restart the Codex daemon: it did not answer, even after stopping it.".into()),
    Err(error) => Err(format!("Could not run {}: {error}", program.display())),
  }
}
