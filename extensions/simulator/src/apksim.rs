//! Runs one APK straight on this machine with `apksim`, the experimental command of Google's Android CLI: no emulator and no virtual
//! device. The tool and its arguments are fixed here; only the file the user picked is passed to it.

use std::{
  io::Write as _,
  path::{Path, PathBuf},
  process::{Child, Command, Stdio},
  sync::{Mutex, MutexGuard},
  time::{Duration, Instant},
};
use ws_extensions::{Task, TaskIo};

/// How long the start is watched for a failure before the app is taken to be running.
const START_WATCH: Duration = Duration::from_secs(5);

/// How long an app asked to stop may take before it is ended.
const STOP_LIMIT: Duration = Duration::from_secs(5);

/// The app `apksim` is showing, kept so that it can be stopped from the panel.
struct Running {
  apk: PathBuf,
  child: Child,
  /// The tool writes here for as long as it runs.
  _log: tempfile::NamedTempFile,
}

/// One app at a time: the panel has one row for it, and every window shows the same machine.
static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

/// The running app, usable after a panic elsewhere.
fn current() -> MutexGuard<'static, Option<Running>> {
  RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The APK that is running now; an app that was closed is forgotten.
pub fn running() -> Option<PathBuf> {
  let mut current = current();
  if current.as_mut().is_some_and(|running| !matches!(running.child.try_wait(), Ok(None))) {
    *current = None;
  }
  current.as_ref().map(|running| running.apk.clone())
}

/// Stops the running app and the processes the tool started for it.
pub fn stop() -> Result<(), String> {
  let Some(mut running) = current().take() else { return Ok(()) };
  signal_group(running.child.id());
  let deadline = Instant::now() + STOP_LIMIT;
  while Instant::now() < deadline {
    if running.child.try_wait().map_err(|error| format!("Could not stop the app: {error}"))?.is_some() {
      return Ok(());
    }
    std::thread::sleep(Duration::from_millis(50));
  }
  running.child.kill().and_then(|()| running.child.wait()).map(drop).map_err(|error| format!("Could not stop the app: {error}"))
}

/// Asks the process group that `id` leads to end. `apksim` runs behind the Android CLI, so ending only the CLI would leave it.
fn signal_group(id: u32) {
  #[cfg(unix)]
  {
    let arguments = ["-TERM".to_owned(), "--".to_owned(), format!("-{id}")];
    let _ = ws_process::run(&ws_process::Invocation::new("kill").args(arguments).timeout(STOP_LIMIT), None);
  }
  #[cfg(not(unix))]
  {
    let _ = id;
  }
}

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

/// Whether the Android CLI has already downloaded `apksim`, so that an APK starts without a long first run.
pub fn downloaded() -> bool {
  let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return false };
  let Ok(packs) = std::fs::read_dir(home.join(".android/cli/packs")) else { return false };
  packs.flatten().any(|pack| pack.path().join("apksim/bin/apksim").is_file())
}

/// Starts the APK and returns once it runs or has clearly failed.
pub fn run(tool: &Path, apk: &Path) -> Result<(), String> {
  if !is_apk(apk) {
    return Err("Choose an .apk file.".into());
  }
  start(tool, apk)
}

/// Whether the file is there and is named as an app package.
fn is_apk(apk: &Path) -> bool {
  apk.is_file() && apk.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("apk"))
}

/// The dialog job of the first run: it downloads `apksim`, showing what the Android CLI says, and then starts the app when one was
/// chosen.
pub struct Prepare {
  pub tool: PathBuf,
  pub apk: Option<PathBuf>,
}

impl Task for Prepare {
  /// The title of the dialog.
  fn title(&self) -> String {
    "Set up apksim".into()
  }

  /// What agreeing to the job means.
  fn intro(&self) -> String {
    "apksim runs an APK without an emulator. Google's Android CLI downloads it the first time (about 600 MB). It is experimental and \
     needs an APK: it has no home screen to open on its own."
      .into()
  }

  /// What happens, in order.
  fn steps(&self) -> Vec<(String, String)> {
    let mut steps = vec![
      ("Android command-line tool".to_owned(), format!("Uses {}.", self.tool.display())),
      ("Download apksim".to_owned(), "Fetched by the Android CLI into ~/.android/cli, once.".to_owned()),
    ];
    if let Some(apk) = &self.apk {
      let name = apk.file_name().map_or_else(|| apk.display().to_string(), |name| name.to_string_lossy().into_owned());
      steps.push(("Start the app".to_owned(), format!("Installs {name} and opens it in a window of its own.")));
    }
    steps
  }

  /// Downloads the tool when it is missing, then starts the app.
  fn run(&self, io: &mut dyn TaskIo) -> Result<(), String> {
    io.step(0);
    if let Some(apk) = self.apk.as_deref().filter(|apk| !is_apk(apk)) {
      return Err(format!("This is not an .apk file: {}", apk.display()));
    }
    io.step(1);
    if !downloaded() {
      download(&self.tool, io)?;
    }
    if let Some(apk) = &self.apk {
      io.step(2);
      io.progress(None, "Starting the app…");
      start(&self.tool, apk)?;
    }
    io.progress(Some(100.), "Ready.");
    Ok(())
  }
}

/// Whether the last thing the tool wrote waits for a yes or no, as a license prompt does.
fn asks_for_consent(text: &str) -> bool {
  let tail = text.trim_end().rsplit(['\n', '\r']).next().unwrap_or_default().to_ascii_lowercase();
  ["(y/n)", "[y/n]", "(yes/no)", "[yes/no]", "y/n?", "y/n:"].iter().any(|question| tail.contains(question))
}

/// The last percentage the tool wrote, as its progress bar does.
fn percent(line: &str) -> Option<f32> {
  let end = line.rfind('%')?;
  let start = line[..end].rfind(|c: char| !c.is_ascii_digit() && c != '.').map_or(0, |at| at + 1);
  line[start..end].parse().ok().filter(|value| (0.0..=100.0).contains(value))
}

/// Asks `apksim` for its version, which makes the Android CLI fetch it, and passes on what the CLI writes while it does. A
/// license it asks to accept is shown in full, and nothing is answered without the user.
fn download(tool: &Path, io: &mut dyn TaskIo) -> Result<(), String> {
  io.progress(None, "Downloading apksim (about 600 MB)…");
  let log = tempfile::NamedTempFile::new().map_err(|error| format!("Could not download apksim: {error}"))?;
  let (out, errors) = (log.reopen(), log.reopen());
  let (out, errors) = (out.map_err(|error| error.to_string())?, errors.map_err(|error| error.to_string())?);
  let mut child = Command::new(tool)
    .args(["apksim", "--", "version"])
    .env("ANDROID_CLI_APKSIM", "1")
    .stdin(Stdio::piped())
    .stdout(out)
    .stderr(errors)
    .spawn()
    .map_err(|error| format!("Could not start the Android CLI: {error}"))?;
  let mut answers = child.stdin.take();
  let (mut shown, mut answered) = (0, 0);
  loop {
    let status = child.try_wait().map_err(|error| format!("Could not check the download: {error}"))?;
    // A progress bar rewrites its line with carriage returns, so those end a line too.
    let text = std::fs::read_to_string(log.path()).unwrap_or_default();
    let lines: Vec<&str> = text.split(['\n', '\r']).filter(|line| !line.trim().is_empty()).collect();
    for line in lines.iter().skip(shown) {
      io.log(line.trim());
      if let Some(value) = percent(line) {
        io.progress(Some(value), "Downloading apksim (about 600 MB)…");
      }
    }
    shown = lines.len();
    if let Some(status) = status {
      return if status.success() || downloaded() {
        Ok(())
      } else {
        Err(format!("apksim could not be downloaded: {}", lines.last().map_or("No message was given.", |line| line.trim())))
      };
    }
    // Each question is answered once: only text written after the last answer can ask again.
    if text.len() > answered && asks_for_consent(&text) {
      let agreed = io.review("Accept what the Android CLI asks?", text.trim());
      answered = text.len();
      if !agreed {
        let _ = child.kill();
        let _ = child.wait();
        return Err("The license was not accepted, so apksim was not installed.".into());
      }
      if let Some(input) = answers.as_mut() {
        input.write_all(b"y\n").and_then(|()| input.flush()).map_err(|error| format!("Could not answer the Android CLI: {error}"))?;
      }
    }
    if io.cancelled() {
      let _ = child.kill();
      let _ = child.wait();
      return Err("Setup cancelled.".into());
    }
    std::thread::sleep(Duration::from_millis(250));
  }
}

/// Runs the tool with the app and returns once it runs or has clearly failed.
fn start(tool: &Path, apk: &Path) -> Result<(), String> {
  // A file takes the tool's messages, so that it never waits for someone to read a pipe.
  let log = tempfile::NamedTempFile::new().map_err(|error| format!("Could not start apksim: {error}"))?;
  let errors = log.reopen().map_err(|error| format!("Could not start apksim: {error}"))?;
  stop()?;
  let mut command = Command::new(tool);
  // A group of its own, so that stopping reaches what the CLI starts.
  #[cfg(unix)]
  std::os::unix::process::CommandExt::process_group(&mut command, 0);
  let mut child = command
    .args(["apksim", "--"])
    .arg(apk)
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
      // A wrong call ends with the tool's help, whose last line says nothing; the first line is the reason then.
      let mut lines = text.lines().filter(|line| !line.trim().is_empty());
      let last = match status.code() {
        Some(2) => lines.next(),
        _ => lines.next_back(),
      }
      .unwrap_or("No message was given.");
      return Err(format!("apksim could not run the app: {}", last.trim()));
    }
    std::thread::sleep(Duration::from_millis(100));
  }
  // Still running: it is kept, to be stopped from the panel or collected once the app it shows is closed.
  *current() = Some(Running { apk: apk.to_path_buf(), child, _log: log });
  Ok(())
}

/// How deep below the project an APK is looked for, and how many entries are looked at before giving up.
const SEARCH_DEPTH: usize = 9;
const SEARCH_ENTRIES: usize = 20_000;

/// The most recently built APK of the project: the newest `.apk` under a `build` or `dist` folder. Test packages, hidden
/// folders, dependencies and links are passed over.
pub fn newest_build(project: &Path) -> Option<PathBuf> {
  let mut pending = vec![(project.to_path_buf(), 0, false)];
  let mut left = SEARCH_ENTRIES;
  let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
  while let Some((folder, depth, in_output)) = pending.pop() {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
      if left == 0 {
        return newest.map(|(_, path)| path);
      }
      left -= 1;
      let name = entry.file_name().to_string_lossy().into_owned();
      let Ok(kind) = entry.file_type() else { continue };
      if kind.is_dir() {
        if depth < SEARCH_DEPTH && !name.starts_with('.') && name != "node_modules" && name != "target" {
          pending.push((entry.path(), depth + 1, in_output || name == "build" || name == "dist"));
        }
      } else if kind.is_file() && in_output && name.ends_with(".apk") && !name.ends_with("-androidTest.apk") {
        let Ok(modified) = entry.metadata().and_then(|metadata| metadata.modified()) else { continue };
        if newest.as_ref().is_none_or(|(time, _)| modified > *time) {
          newest = Some((modified, entry.path()));
        }
      }
    }
  }
  newest.map(|(_, path)| path)
}
