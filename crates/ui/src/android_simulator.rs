//! Locate Android SDK tools and launch only virtual devices reported by the emulator.

use std::{
  path::{Path, PathBuf},
  process::{Command, Stdio},
  time::{Duration, Instant},
};

/// Locate the bundled installer prepared in the application data directory.
pub(crate) fn setup_path() -> PathBuf {
  ws_storage::data_dir().join("simulator").join("android-setup.command")
}

/// Write the bundled installer on the extension worker before the workspace starts it.
pub(crate) fn prepare_setup() -> Result<(), String> {
  #[cfg(target_os = "macos")]
  {
    // Write atomically so another setup request cannot truncate the installer while Bash is reading it.
    let script = setup_path();
    std::fs::create_dir_all(script.parent().expect("setup script has a parent"))
      .and_then(|()| ws_storage::write_atomic(&script, include_bytes!("../../../scripts/android-simulator-setup.sh")))
      .map_err(|error| format!("Could not prepare Android setup: {error}"))
  }
  #[cfg(not(target_os = "macos"))]
  {
    Err("Android setup is currently available on macOS only.".into())
  }
}

/// Locate the SDK emulator using configured SDK directories, platform defaults, or the user's PATH.
pub(crate) fn emulator_path() -> PathBuf {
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
fn default_sdk() -> Option<std::ffi::OsString> {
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
pub(crate) fn devices(executable: &Path) -> Result<Vec<String>, String> {
  let output = Command::new(executable).arg("-list-avds").stdin(Stdio::null()).output().map_err(|error| {
    // A missing executable is an expected setup state, so explain the action instead of exposing an OS error.
    if error.kind() == std::io::ErrorKind::NotFound {
      "Android SDK tools are not installed. Set up the Android Emulator to get started.".to_owned()
    } else {
      format!("Could not run Android Emulator: {error}")
    }
  })?;
  if !output.status.success() {
    return Err(format!("Could not list Android devices: {}", String::from_utf8_lossy(&output.stderr).trim()));
  }
  Ok(String::from_utf8_lossy(&output.stdout).lines().map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned).collect())
}

/// Start a configured AVD without allowing a script to choose commands or additional arguments.
pub(crate) fn open(executable: &Path, name: &str) -> Result<(), String> {
  // Recheck the list at click time so stale or fabricated identifiers cannot become process arguments.
  if name.starts_with('-') || !devices(executable)?.iter().any(|device| device == name) {
    return Err("This Android device is no longer available. Refresh the device list.".into());
  }
  let mut child = Command::new(executable)
    .args(["-avd", name])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .spawn()
    .map_err(|error| format!("Could not start Android Emulator: {error}"))?;
  // Wait for the named virtual device on the extension worker rather than treating process spawn as boot completion.
  let adb_name = if cfg!(windows) { "adb.exe" } else { "adb" };
  let adb = executable.parent().and_then(Path::parent).map(|sdk| sdk.join("platform-tools").join(adb_name)).filter(|path| path.is_file());
  // Older SDK layouts without ADB still report immediate process failures.
  if adb.is_none() {
    std::thread::sleep(Duration::from_millis(200));
  }
  let deadline = Instant::now() + Duration::from_secs(120);
  let result = loop {
    if let Some(status) = child.try_wait().map_err(|error| format!("Could not check Android Emulator: {error}"))? {
      if adb.is_none() && status.success() {
        return Ok(());
      }
      return Err(format!("Android Emulator closed before startup completed ({status}). Check the virtual device configuration."));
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
  std::thread::spawn(move || {
    let _ = child.wait();
  });
  result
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

/// Delete a stopped virtual device through the SDK that owns the emulator.
pub(crate) fn delete(executable: &Path, name: &str) -> Result<(), String> {
  // Resolve only names from the current SDK, and let its manager locate and remove the device files.
  if name.starts_with('-') || !devices(executable)?.iter().any(|device| device == name) {
    return Err("This Android device is no longer available. Refresh the device list.".into());
  }
  let sdk = executable.parent().and_then(Path::parent).ok_or("Could not locate the Android SDK.")?;
  let tool = if cfg!(windows) { "avdmanager.bat" } else { "avdmanager" };
  let manager = sdk.join("cmdline-tools/latest/bin").join(tool);
  let command = || {
    let mut command = Command::new(&manager);
    let java = sdk.join(".runtime/temurin-21/Contents/Home");
    // The installer can provide an isolated JDK that GUI launches do not inherit.
    if java.join("bin/java").is_file() {
      command.env("JAVA_HOME", java);
    }
    command.stdin(Stdio::null());
    command
  };
  let list = command().args(["list", "avd"]).output().map_err(|error| format!("Could not run Android Virtual Device Manager: {error}"))?;
  if !list.status.success() {
    return Err(format!("Could not locate the Android device: {}", String::from_utf8_lossy(&list.stderr).trim()));
  }
  let listing = String::from_utf8_lossy(&list.stdout);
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
  let output = command().args(["delete", "avd", "--name", name]).output().map_err(|error| format!("Could not delete the Android device: {error}"))?;
  if !output.status.success() || devices(executable)?.iter().any(|device| device == name) {
    return Err(format!("Could not delete the Android device. {}", String::from_utf8_lossy(&output.stderr).trim()));
  }
  Ok(())
}
