//! Runs one APK straight on this machine with `apksim`, the experimental command of Google's Android CLI: no emulator and no virtual
//! device. The tool and its arguments are fixed here; only the file the user picked is passed to it.

use std::{
  path::{Path, PathBuf},
  process::{Command, Stdio},
  time::{Duration, Instant},
};

/// How long the start is watched for a failure before the app is taken to be running.
const START_WATCH: Duration = Duration::from_secs(5);

/// The Android CLI of this machine, when it is one that can have `apksim`: Apple Silicon macOS and x86_64 Linux only.
pub fn command_line_tool() -> Option<PathBuf> {
  if !cfg!(any(all(target_os = "macos", target_arch = "aarch64"), all(target_os = "linux", target_arch = "x86_64"))) {
    return None;
  }
  // GUI apps may not inherit the shell's PATH, so the usual install folders are looked at as well.
  let path = std::env::var_os("PATH").unwrap_or_default();
  std::env::split_paths(&path)
    .chain(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from))
    .map(|directory| directory.join("android"))
    .find(|candidate| candidate.is_file())
}

/// Starts the APK and returns once it runs or has clearly failed. The first run downloads the tool itself, which takes a while.
pub fn run(tool: &Path, apk: &Path) -> Result<(), String> {
  if !apk.is_file() || !apk.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("apk")) {
    return Err("Choose an .apk file.".into());
  }
  start(tool, Some(apk))
}

/// Starts apksim with no app in it.
pub fn open(tool: &Path) -> Result<(), String> {
  start(tool, None)
}

/// Runs the tool, with the app if one is given, and returns once it runs or has clearly failed.
fn start(tool: &Path, apk: Option<&Path>) -> Result<(), String> {
  // A file takes the tool's messages, so that it never waits for someone to read a pipe.
  let log = tempfile::NamedTempFile::new().map_err(|error| format!("Could not start apksim: {error}"))?;
  let errors = log.reopen().map_err(|error| format!("Could not start apksim: {error}"))?;
  let mut child = Command::new(tool)
    .args(["apksim", "--"])
    .args(apk)
    // The command is off unless asked for.
    .env("ANDROID_CLI_APKSIM", "1")
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(errors)
    .spawn()
    .map_err(|error| format!("Could not start apksim: {error}"))?;
  let deadline = Instant::now() + START_WATCH;
  while Instant::now() < deadline {
    if let Some(status) = child.try_wait().map_err(|error| format!("Could not check apksim: {error}"))? {
      if status.success() {
        return Ok(());
      }
      let text = std::fs::read_to_string(log.path()).unwrap_or_default();
      let last = text.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("No message was given.");
      return Err(format!("apksim could not run the app: {}", last.trim()));
    }
    std::thread::sleep(Duration::from_millis(100));
  }
  // Still running: it is left to itself and collected when the app it shows is closed. The log stays until then.
  std::thread::spawn(move || {
    let _ = child.wait();
    drop(log);
  });
  Ok(())
}
