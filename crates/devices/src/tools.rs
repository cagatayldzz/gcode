//! Developer tools for the app being worked on: put it on the device and open it, open a deep link, and record the screen.
//! The commands are fixed here; only a file the user picked and a link they typed are passed on.

use super::{check_id, run::within, stop_in_background, Android, Device, Simctl, LONG, SHORT};
use std::{
  path::{Path, PathBuf},
  process::{Child, Command, Stdio},
  time::{Duration, Instant},
};

/// How long installing an app may take.
const INSTALL: Duration = Duration::from_secs(180);

/// How long a recorder has to finish its file after being told to stop.
const FINISH: Duration = Duration::from_secs(30);

/// Where a recording is kept on an Android device until it is fetched.
const REMOTE_RECORDING: &str = "/sdcard/panel-recording.mp4";

/// The most lines of a device's log that are answered at once.
const LOG_LINES: usize = 200;

/// A link with a scheme and nothing that could be read as more than one address.
pub fn check_link(link: &str) -> Result<(), String> {
  let scheme = link.split_once(':').map(|(scheme, _)| scheme).unwrap_or_default();
  let named = scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
  if named && !link.chars().any(|c| c.is_whitespace() || c.is_control()) {
    Ok(())
  } else {
    Err("Enter a link with its scheme, such as myapp://path or https://example.com.".into())
  }
}

/// `text` as one word for the shell of an Android device, which reads the arguments of `adb shell` again.
fn shell_word(text: &str) -> String {
  format!("'{}'", text.replace('\'', r"'\''"))
}

impl Simctl {
  /// Installs a simulator build (an `.app` folder) and opens it. Answers what happened.
  pub fn install(&self, id: &str, app: &Path) -> Result<String, String> {
    check_id(id)?;
    if !app.is_dir() || app.extension().is_none_or(|extension| extension != "app") {
      return Err("Choose an .app folder built for the simulator.".into());
    }
    let path = app.to_string_lossy();
    self.run(&["install", id, &path], INSTALL, "Could not install the app")?;
    let properties = app.join("Info.plist");
    let properties = properties.to_string_lossy();
    let read = ws_process::Invocation::new("plutil").args(["-extract", "CFBundleIdentifier", "raw", "-o", "-", &properties]).timeout(SHORT);
    let bundle = ws_process::run(&read, None).ok().filter(|output| output.success).map(|output| output.stdout.trim().to_owned());
    match bundle.filter(|bundle| !bundle.is_empty() && !bundle.starts_with('-')) {
      Some(bundle) => {
        self.run(&["launch", id, &bundle], LONG, "The app was installed, but could not be opened")?;
        Ok("The app was installed and opened.".into())
      }
      None => Ok("The app was installed. Open it from the device.".into()),
    }
  }

  /// The program and arguments that print the device's log as it is written, to run in a terminal.
  pub fn log_command(&self, id: &str) -> Result<(String, Vec<String>), String> {
    check_id(id)?;
    let args = ["simctl", "spawn", id, "log", "stream", "--style", "compact"].map(str::to_owned);
    Ok((self.program.to_string_lossy().into_owned(), args.into()))
  }

  /// Opens a link on the device, as tapping it would.
  pub fn open_link(&self, id: &str, link: &str) -> Result<(), String> {
    check_id(id)?;
    check_link(link)?;
    self.run(&["openurl", id, link], SHORT, "Could not open the link").map(drop)
  }

  /// Starts recording the screen into a file in `scratch`.
  pub fn record(&self, id: &str, scratch: &Path) -> Result<Recording, String> {
    check_id(id)?;
    let file = scratch.join(format!("{id}.mp4"));
    let child = Command::new(&self.program)
      .args(["simctl", "io", id, "recordVideo", "--codec=h264", "--force"])
      .arg(&file)
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null())
      .spawn()
      .map_err(|error| format!("Could not start the recording: {error}"))?;
    Ok(Recording { child: Some(child), file, device: None })
  }
}

impl Android {
  /// Installs an `.apk` over what is there and opens it when the SDK can tell which app it is. Answers what happened.
  pub fn install(&self, serial: &str, apk: &Path) -> Result<String, String> {
    if !apk.is_file() || apk.extension().is_none_or(|extension| !extension.eq_ignore_ascii_case("apk")) {
      return Err("Choose an .apk file.".into());
    }
    let path = apk.to_string_lossy();
    within(Command::new(&self.adb).args(["-s", serial, "install", "-r", &path]), INSTALL, None)
      .map_err(|error| format!("Could not install the app: {error}"))?;
    let Some(app) = self.application_id(apk) else {
      return Ok("The app was installed. Open it from the device.".into());
    };
    let launch = ["-s", serial, "shell", "monkey", "-p", &app, "-c", "android.intent.category.LAUNCHER", "1"];
    self.adb_text(&launch, None).map_err(|error| format!("The app was installed, but could not be opened: {error}"))?;
    Ok("The app was installed and opened.".into())
  }

  /// The application id of an APK, read by the SDK's own analyzer; `None` when the command-line tools are not installed.
  fn application_id(&self, apk: &Path) -> Option<String> {
    let sdk = self.adb.parent()?.parent()?;
    let analyzer = sdk.join("cmdline-tools/latest/bin/apkanalyzer");
    if !analyzer.is_file() {
      return None;
    }
    let mut command = Command::new(analyzer);
    command.args(["manifest", "application-id"]).arg(apk);
    // The setup of the SDK can provide a JDK that apps started from the desktop do not inherit.
    let java = sdk.join(".runtime/temurin-21/Contents/Home");
    if java.join("bin/java").is_file() {
      command.env("JAVA_HOME", java);
    }
    let answer = String::from_utf8_lossy(&within(&mut command, SHORT, None).ok()?).trim().to_owned();
    let plain = !answer.is_empty() && answer.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_');
    plain.then_some(answer)
  }

  /// The program and arguments that print the device's log as it is written, to run in a terminal. It starts with the last lines,
  /// not the whole buffer.
  pub fn log_command(&self, serial: &str) -> (String, Vec<String>) {
    let args = ["-s", serial, "logcat", "-v", "color", "-T", "200"].map(str::to_owned);
    (self.adb.to_string_lossy().into_owned(), args.into())
  }

  /// Opens a link on the device, as tapping it would.
  pub fn open_link(&self, serial: &str, link: &str) -> Result<(), String> {
    check_link(link)?;
    let word = shell_word(link);
    let answer = self
      .adb_text(&["-s", serial, "shell", "am", "start", "-a", "android.intent.action.VIEW", "-d", &word, "2>&1"], None)
      .map_err(|error| format!("Could not open the link: {error}"))?;
    // `am` says that nothing handles a link, on its error channel, and still ends successfully.
    match answer.lines().find(|line| line.starts_with("Error:")) {
      Some(error) => Err(format!("Could not open the link: {}", error.trim_start_matches("Error:").trim())),
      None => Ok(()),
    }
  }

  /// Starts recording the screen on the device; Android ends a recording by itself after three minutes.
  pub fn record(&self, serial: &str, scratch: &Path) -> Result<Recording, String> {
    let mut command = Command::new(&self.adb);
    // Recording goes on in the background without a console window.
    ws_process::hide_console(&mut command);
    let child = command
      .args(["-s", serial, "shell", "screenrecord", REMOTE_RECORDING])
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null())
      .spawn()
      .map_err(|error| format!("Could not start the recording: {error}"))?;
    Ok(Recording { child: Some(child), file: scratch.join(format!("{serial}.mp4")), device: Some((self.clone(), serial.to_owned())) })
  }
}

/// A recording of a screen that is under way. Dropping it gives it up.
#[derive(Debug)]
pub struct Recording {
  child: Option<Child>,
  /// Where the finished video is on this computer.
  file: PathBuf,
  /// Set for Android, where the video is made on the device.
  device: Option<(Android, String)>,
}

impl Recording {
  /// Stops the recording and answers the file with the video.
  pub fn finish(mut self) -> Result<PathBuf, String> {
    let mut child = self.child.take().ok_or("The recording was already stopped.")?;
    // Only an interrupt lets a recorder write the end of its file.
    match &self.device {
      Some((tool, serial)) => {
        let _ = tool.adb_text(&["-s", serial, "shell", "pkill", "-INT", "screenrecord"], None);
      }
      None => {
        let interrupt = ws_process::Invocation::new("kill").args(["-INT".to_owned(), child.id().to_string()]).timeout(SHORT);
        let _ = ws_process::run(&interrupt, None);
      }
    }
    let deadline = Instant::now() + FINISH;
    while child.try_wait().map_err(|error| format!("Could not stop the recording: {error}"))?.is_none() {
      if Instant::now() >= deadline {
        stop_in_background(child);
        return Err("The recording did not stop in time.".into());
      }
      std::thread::sleep(Duration::from_millis(100));
    }
    if let Some((tool, serial)) = &self.device {
      let file = self.file.to_string_lossy();
      tool.adb_text(&["-s", serial, "pull", REMOTE_RECORDING, &file], None).map_err(|error| format!("Could not fetch the video: {error}"))?;
      let _ = tool.adb_text(&["-s", serial, "shell", "rm", REMOTE_RECORDING], None);
    }
    if self.file.is_file() {
      Ok(self.file.clone())
    } else {
      Err("No video was recorded. The device may have been turned off.".into())
    }
  }
}

impl Drop for Recording {
  /// End a recorder that was not asked for its video.
  fn drop(&mut self) {
    if let Some(child) = self.child.take() {
      stop_in_background(child);
    }
  }
}

impl Device {
  /// The last lines of the device's log, for a viewer that cannot follow it.
  pub fn log_tail(&self) -> Result<String, String> {
    let mut command = match self {
      Device::Ios { tool, id, .. } => {
        check_id(id)?;
        let mut command = Command::new(&tool.program);
        command.args(["simctl", "spawn", id, "log", "show", "--last", "30s", "--style", "compact"]);
        command
      }
      Device::Android { tool, serial, .. } => {
        let mut command = Command::new(&tool.adb);
        command.args(["-s", serial, "logcat", "-d", "-t", &LOG_LINES.to_string()]);
        command
      }
    };
    let bytes = within(&mut command, SHORT, None).map_err(|error| format!("Could not read the log: {error}"))?;
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().collect();
    Ok(lines[lines.len().saturating_sub(LOG_LINES)..].join("\n"))
  }

  /// Installs the app at `path` (an `.app` folder for iOS, an `.apk` for Android) and opens it.
  pub fn install(&self, path: &Path) -> Result<String, String> {
    match self {
      Device::Ios { tool, id, .. } => tool.install(id, path),
      Device::Android { tool, serial, .. } => tool.install(serial, path),
    }
  }

  /// The command that follows the device's log.
  pub fn log_command(&self) -> Result<(String, Vec<String>), String> {
    match self {
      Device::Ios { tool, id, .. } => tool.log_command(id),
      Device::Android { tool, serial, .. } => Ok(tool.log_command(serial)),
    }
  }

  /// Opens a deep link or web address on the device.
  pub fn open_link(&self, link: &str) -> Result<(), String> {
    match self {
      Device::Ios { tool, id, .. } => tool.open_link(id, link),
      Device::Android { tool, serial, .. } => tool.open_link(serial, link),
    }
  }

  /// Starts recording the screen, using `scratch` for the file.
  pub fn record(&self, scratch: &Path) -> Result<Recording, String> {
    std::fs::create_dir_all(scratch).map_err(|error| format!("Could not start the recording: {error}"))?;
    match self {
      Device::Ios { tool, id, .. } => tool.record(id, scratch),
      Device::Android { tool, serial, .. } => tool.record(serial, scratch),
    }
  }
}
