//! Locate Android SDK tools and launch only virtual devices reported by the emulator.

use std::{
  path::{Path, PathBuf},
  process::{Command, Stdio},
};

/// Write the bundled setup script into app data and open it interactively on macOS.
pub(crate) fn open_setup() -> Result<(), String> {
  #[cfg(target_os = "macos")]
  {
    use std::os::unix::fs::PermissionsExt as _;
    // The script pauses for approval and displays Google's license prompts before installing anything.
    let folder = ws_storage::data_dir().join("simulator");
    std::fs::create_dir_all(&folder).map_err(|error| format!("Could not prepare Android setup: {error}"))?;
    let script = folder.join("android-setup.command");
    std::fs::write(&script, include_str!("../../../scripts/android-simulator-setup.sh"))
      .map_err(|error| format!("Could not prepare Android setup: {error}"))?;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).map_err(|error| format!("Could not prepare Android setup: {error}"))?;
    let output =
      Command::new("open").args(["-a", "Terminal"]).arg(&script).output().map_err(|error| format!("Could not open Android setup: {error}"))?;
    if !output.status.success() {
      return Err(format!("Could not open Android setup: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    Ok(())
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
  // Catch immediate SDK or configuration failures while the extension worker remains off the UI thread.
  std::thread::sleep(std::time::Duration::from_millis(200));
  if let Some(status) = child.try_wait().map_err(|error| format!("Could not check Android Emulator: {error}"))? {
    return if status.success() {
      Ok(())
    } else {
      Err(format!("Android Emulator exited immediately ({status}). Check the SDK and virtual device configuration."))
    };
  }
  // Reap the child after the user closes the emulator without blocking the extension worker.
  std::thread::spawn(move || {
    let _ = child.wait();
  });
  Ok(())
}
