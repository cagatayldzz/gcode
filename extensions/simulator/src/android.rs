//! Locate Android SDK tools and launch only virtual devices reported by the emulator.

use std::{
  path::{Path, PathBuf},
  process::{Command, Stdio},
  time::{Duration, Instant},
};

/// Locate the SDK emulator using configured SDK directories, platform defaults, or the user's PATH.
pub fn emulator_path() -> PathBuf {
  let executable = if cfg!(windows) { "emulator.exe" } else { "emulator" };
  // GUI apps may not inherit the shell's PATH, so check Android's documented SDK locations first.
  let roots = [std::env::var_os("ANDROID_HOME"), std::env::var_os("ANDROID_SDK_ROOT"), default_sdk()];
  for root in roots.into_iter().flatten() {
    let candidate = PathBuf::from(root).join("emulator").join(executable);
    if candidate.is_file() {
      return candidate;
    }
  }
  if let Some(path) = std::env::var_os("PATH") {
    for directory in std::env::split_paths(&path) {
      let candidate = directory.join(executable);
      if candidate.is_file() {
        return candidate;
      }
    }
  }
  PathBuf::from(executable)
}

/// Find the conventional Android Studio SDK location for the current platform.
pub fn default_sdk() -> Option<std::ffi::OsString> {
  #[cfg(target_os = "macos")]
  let root = std::env::var_os("HOME").map(PathBuf::from).map(|path| path.join("Library/Android/sdk"));
  #[cfg(target_os = "linux")]
  let root = std::env::var_os("HOME").map(PathBuf::from).map(|path| path.join("Android/Sdk"));
  #[cfg(target_os = "windows")]
  let root = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).map(|path| path.join("Android/Sdk"));
  #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
  let root: Option<PathBuf> = None;
  root.map(PathBuf::into_os_string)
}

/// List configured AVD names using a host-selected emulator executable.
pub fn devices(executable: &Path) -> Result<Vec<String>, String> {
  let invocation = ws_process::Invocation::new(executable.to_string_lossy()).args(["-list-avds"]).timeout(std::time::Duration::from_secs(30));
  let output = ws_process::run(&invocation, None).map_err(|failure| match failure {
    // A missing executable is an expected setup state, so explain the action instead of exposing an OS error.
    ws_process::Failure::NotStarted(_) if !executable.exists() => {
      "Android SDK tools are not installed. Set up the Android Emulator to get started.".to_owned()
    }
    other => format!("Could not run Android Emulator: {}", other.detail()),
  })?;
  if !output.success {
    return Err(format!("Could not list Android devices: {}", output.stderr.trim()));
  }
  Ok(output.stdout.lines().map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned).collect())
}

/// How long a starting device is waited for; its window stays open when it takes longer.
const BOOT: Duration = Duration::from_secs(120);

/// How long a device may take to turn off.
const STOP: Duration = Duration::from_secs(60);

/// The most lines of the emulator's messages that are told as the reason of a failure.
const REASON_LINES: usize = 3;

/// Start a configured AVD without allowing a script to choose commands or additional arguments. One that runs already is not
/// started a second time, and nothing is written to the device.
pub fn open(executable: &Path, name: &str) -> Result<(), String> {
  // Recheck the list at click time so stale or fabricated identifiers cannot become process arguments.
  if name.starts_with('-') || !devices(executable)?.iter().any(|device| device == name) {
    return Err("This Android device is no longer available. Refresh the device list.".into());
  }
  let adb = adb_path(executable);
  let deadline = Instant::now() + BOOT;
  let avd_home = avd_home();
  let running = adb.as_ref().is_some_and(|adb| serial_of(adb, name, deadline).is_some()) || avd_home.as_ref().is_some_and(|home| locked(home, name));
  let mut started = None;
  if !running {
    // Its messages go to a file, so that a failed start can say why.
    let log = tempfile::NamedTempFile::new().map_err(|error| format!("Could not start Android Emulator: {error}"))?;
    let output = || log.reopen().map_err(|error| format!("Could not start Android Emulator: {error}"));
    // Virtual devices made with a tiny default profile look blurry when the host scales them up, so give them a phone display.
    let child = Command::new(executable)
      .args(["-avd", name])
      .args(avd_home.map(|home| display_arguments(&home, name)).unwrap_or_default())
      .stdin(Stdio::null())
      .stdout(output()?)
      .stderr(output()?)
      .spawn()
      .map_err(|error| format!("Could not start Android Emulator: {error}"))?;
    started = Some((child, log));
  }
  // Older SDK layouts without ADB still report immediate process failures.
  if adb.is_none() {
    std::thread::sleep(Duration::from_millis(200));
  }
  // Wait for the named virtual device on the extension worker rather than treating process spawn as boot completion.
  let result = loop {
    if let Some((child, log)) = started.as_mut() {
      if let Some(status) = child.try_wait().map_err(|error| format!("Could not check Android Emulator: {error}"))? {
        if adb.is_none() && status.success() {
          return Ok(());
        }
        let reason = reason_in(log.path());
        let reason = if reason.is_empty() { format!("It ended with {status}. Check the virtual device configuration.") } else { reason };
        return Err(format!("Android Emulator closed before startup completed. {reason}"));
      }
    }
    if adb.as_ref().is_none_or(|adb| boot_completed(adb, name, deadline)) {
      break Ok(());
    }
    if Instant::now() >= deadline {
      break Err("Android Emulator is still starting. Check the emulator window for its current status.".into());
    }
    std::thread::sleep(Duration::from_secs(1));
  };
  // Keep a slow emulator running after the readiness deadline and reap it whenever it closes.
  if let Some((mut child, log)) = started {
    std::thread::spawn(move || {
      let _ = child.wait();
      drop(log);
    });
  }
  result
}

/// The `adb` of the SDK the emulator belongs to.
fn adb_path(executable: &Path) -> Option<PathBuf> {
  let name = if cfg!(windows) { "adb.exe" } else { "adb" };
  executable.parent().and_then(Path::parent).map(|sdk| sdk.join("platform-tools").join(name)).filter(|path| path.is_file())
}

/// The serials of the emulators `adb` knows.
fn emulators(adb: &Path, deadline: Instant) -> Vec<String> {
  let listing = adb_output(adb, &["devices"], deadline).unwrap_or_default();
  let serials = listing.lines().filter_map(|line| line.split_once('\t')).map(|(serial, _)| serial);
  serials.filter(|serial| serial.starts_with("emulator-")).map(str::to_owned).collect()
}

/// The virtual device an emulator runs.
fn name_of(adb: &Path, serial: &str, deadline: Instant) -> Option<String> {
  adb_output(adb, &["-s", serial, "emu", "avd", "name"], deadline)?.lines().next().map(|line| line.trim().to_owned())
}

/// The serial of the running emulator of a virtual device.
fn serial_of(adb: &Path, name: &str, deadline: Instant) -> Option<String> {
  emulators(adb, deadline).into_iter().find(|serial| name_of(adb, serial, deadline).as_deref() == Some(name))
}

/// Whether an emulator holds the device's lock: one that was just started is not known to `adb` yet, but has written it. A lock
/// left behind by an emulator that crashed names a process that is gone.
fn locked(avd_home: &Path, name: &str) -> bool {
  let lock = avd_home.join(format!("{name}.avd/hardware-qemu.ini.lock"));
  let text = std::fs::read_to_string(&lock).or_else(|_| std::fs::read_to_string(lock.join("pid")));
  let id = text.ok().and_then(|text| text.trim_matches(|c: char| !c.is_ascii_digit()).parse::<u32>().ok());
  id.is_some_and(|id| {
    let check = ws_process::Invocation::new("kill").args(["-0".to_owned(), id.to_string()]).timeout(Duration::from_secs(3)).routine();
    ws_process::run(&check, None).is_ok_and(|output| output.success)
  })
}

/// The names of the virtual devices whose emulators answer.
pub fn running(executable: &Path) -> Vec<String> {
  let Some(adb) = adb_path(executable) else { return Vec::new() };
  let deadline = Instant::now() + Duration::from_secs(10);
  emulators(&adb, deadline).iter().filter_map(|serial| name_of(&adb, serial, deadline)).collect()
}

/// Turn a running virtual device off and wait until it is gone.
pub fn stop(executable: &Path, name: &str) -> Result<(), String> {
  let adb = adb_path(executable).ok_or("Turning a device off needs the Android platform tools.")?;
  let deadline = Instant::now() + STOP;
  let serial = serial_of(&adb, name, deadline).ok_or("This device is not running, or does not answer yet.")?;
  adb_output(&adb, &["-s", &serial, "emu", "kill"], deadline).ok_or("Could not turn the virtual device off.")?;
  // It saves its state before it goes, so the answer to `kill` is not the end of it.
  while emulators(&adb, deadline).contains(&serial) {
    if Instant::now() >= deadline {
      return Err("The virtual device did not turn off in time.".into());
    }
    std::thread::sleep(Duration::from_millis(500));
  }
  Ok(())
}

/// The lines of the emulator's messages that say what went wrong: its errors, or else its last words.
fn reason_in(log: &Path) -> String {
  let bytes = std::fs::read(log).unwrap_or_default();
  let text = String::from_utf8_lossy(&bytes[bytes.len().saturating_sub(16 * 1024)..]).into_owned();
  let lines: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
  let errors: Vec<&str> = lines.iter().copied().filter(|line| ["ERROR", "FATAL", "PANIC", "error:"].iter().any(|mark| line.contains(mark))).collect();
  let told = if errors.is_empty() { &lines } else { &errors };
  told[told.len().saturating_sub(REASON_LINES)..].join(" ")
}

/// Locate the directory that holds the virtual device definitions, honouring Android's override variable.
pub(crate) fn avd_home() -> Option<PathBuf> {
  std::env::var_os("ANDROID_AVD_HOME")
    .map(PathBuf::from)
    .or_else(|| std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(|home| PathBuf::from(home).join(".android/avd")))
}

/// Turn on the virtual keyboard of a device made by the SDK command-line tools, which leave it off.
pub fn enable_keyboard(avd_home: &Path, name: &str) -> std::io::Result<()> {
  let path = avd_home.join(format!("{name}.avd")).join("config.ini");
  let config = std::fs::read_to_string(&path)?;
  let is_keyboard = |line: &str| line.split_once('=').is_some_and(|(key, _)| key.trim() == "hw.keyboard");
  // Leave the file untouched when the device already has the keyboard.
  if config.lines().any(|line| is_keyboard(line) && line.split_once('=').is_some_and(|(_, value)| value.trim() == "yes")) {
    return Ok(());
  }
  // Replace the existing setting, or add it when the file does not mention it, keeping every other line as it was.
  let mut lines: Vec<String> = config.lines().map(|line| if is_keyboard(line) { "hw.keyboard=yes".to_owned() } else { line.to_owned() }).collect();
  if !lines.iter().any(|line| is_keyboard(line)) {
    lines.push("hw.keyboard=yes".to_owned());
  }
  ws_storage::write_atomic(&path, format!("{}\n", lines.join("\n")).as_bytes())
}

/// Narrowest screen, in pixels, that still looks sharp on a high-density host display.
const MIN_SHARP_WIDTH: u32 = 720;

/// Phone-sized display flags for a virtual device whose own screen is too small, or nothing when it is fine.
pub fn display_arguments(avd_home: &Path, name: &str) -> Vec<String> {
  // The configuration is optional: a missing or unreadable file means the device keeps its own settings.
  let Ok(config) = std::fs::read_to_string(avd_home.join(format!("{name}.avd")).join("config.ini")) else { return Vec::new() };
  let width = config
    .lines()
    .filter_map(|line| line.split_once('='))
    .find(|(key, _)| key.trim() == "hw.lcd.width")
    .and_then(|(_, value)| value.trim().parse::<u32>().ok());
  // Leave devices the user sized deliberately alone, and override only the small default profile.
  // The saved snapshot was taken at the old size, so it is neither loaded nor replaced: the device stays as its owner left it.
  match width {
    Some(width) if width < MIN_SHARP_WIDTH => ["-skin", "1080x2400", "-dpi-device", "420", "-no-snapshot"].map(str::to_owned).to_vec(),
    _ => Vec::new(),
  }
}

/// Check only the AVD requested by the user, even if several emulators are connected.
fn boot_completed(adb: &Path, name: &str, deadline: Instant) -> bool {
  let Some(devices) = adb_output(adb, &["devices"], deadline) else { return false };
  devices.lines().filter_map(|line| line.split_once('\t')).filter(|(serial, state)| serial.starts_with("emulator-") && *state == "device").any(
    |(serial, _)| {
      adb_output(adb, &["-s", serial, "emu", "avd", "name"], deadline).is_some_and(|output| output.lines().next() == Some(name))
        && adb_output(adb, &["-s", serial, "shell", "getprop", "sys.boot_completed"], deadline).is_some_and(|output| output.trim() == "1")
    },
  )
}

/// Bound each ADB probe so an unresponsive ADB server cannot keep the row busy indefinitely.
fn adb_output(adb: &Path, args: &[&str], deadline: Instant) -> Option<String> {
  let deadline = deadline.min(Instant::now() + Duration::from_secs(3));
  if Instant::now() >= deadline {
    return None;
  }
  // A file lets the child finish without waiting for the worker to drain a pipe.
  let mut output = tempfile::NamedTempFile::new().ok()?;
  let mut child = Command::new(adb).args(args).stdin(Stdio::null()).stdout(output.reopen().ok()?).stderr(Stdio::null()).spawn().ok()?;
  loop {
    match child.try_wait() {
      Ok(Some(status)) => {
        use std::io::Read as _;
        let mut text = String::new();
        return (status.success() && output.read_to_string(&mut text).is_ok()).then_some(text);
      }
      Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
      _ => {
        let _ = child.kill();
        let _ = child.wait();
        return None;
      }
    }
  }
}

/// One run of the SDK's device manager, with a time limit.
fn manage(sdk: &Path, manager: &Path) -> ws_process::Invocation {
  let invocation = ws_process::Invocation::new(manager.to_string_lossy()).timeout(Duration::from_secs(120));
  let java = sdk.join(".runtime/temurin-21/Contents/Home");
  // The installer can provide an isolated JDK that GUI launches do not inherit.
  if java.join("bin/java").is_file() {
    invocation.env("JAVA_HOME", java.to_string_lossy())
  } else {
    invocation
  }
}

/// Delete a stopped virtual device through the SDK that owns the emulator.
pub fn delete(executable: &Path, name: &str) -> Result<(), String> {
  // Resolve only names from the current SDK, and let its manager locate and remove the device files.
  if name.starts_with('-') || !devices(executable)?.iter().any(|device| device == name) {
    return Err("This Android device is no longer available. Refresh the device list.".into());
  }
  let sdk = executable.parent().and_then(Path::parent).ok_or("Could not locate the Android SDK.")?;
  let tool = if cfg!(windows) { "avdmanager.bat" } else { "avdmanager" };
  let manager = sdk.join("cmdline-tools/latest/bin").join(tool);
  let list = ws_process::run(&manage(sdk, &manager).args(["list", "avd"]), None)
    .map_err(|failure| format!("Could not run Android Virtual Device Manager: {}", failure.detail()))?;
  if !list.success {
    return Err(format!("Could not locate the Android device: {}", list.stderr.trim()));
  }
  let listing = list.stdout;
  let path = listing
    .lines()
    .map(str::trim)
    .skip_while(|line| line.strip_prefix("Name:").map(str::trim) != Some(name))
    .skip(1)
    .take_while(|line| !line.starts_with("Name:"))
    .find_map(|line| line.strip_prefix("Path:").map(str::trim))
    .map(Path::new)
    .filter(|path| path.is_absolute() && path.is_dir())
    .ok_or("Could not locate the Android device’s data folder. Refresh the device list.")?;
  // Refuse to remove files while an emulator instance holds its hardware configuration lock.
  match path.join("hardware-qemu.ini.lock").try_exists() {
    Ok(false) => {}
    Ok(true) => return Err("Close the Android Emulator before deleting this device.".into()),
    Err(error) => return Err(format!("Could not check whether the emulator is running: {error}")),
  }
  let output = ws_process::run(&manage(sdk, &manager).args(["delete", "avd", "--name", name]), None)
    .map_err(|failure| format!("Could not delete the Android device: {}", failure.detail()))?;
  if !output.success || devices(executable)?.iter().any(|device| device == name) {
    return Err(format!("Could not delete the Android device. {}", output.stderr.trim()));
  }
  Ok(())
}
