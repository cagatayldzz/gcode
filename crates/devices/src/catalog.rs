//! Which devices this computer has, and the tools that reach them, for a caller without a device list of its own.

use super::{run::within, Android, Axe, Simctl, ANDROID_PREFIX, SHORT};
use std::process::Command;

/// The tools of one computer. What is missing is kept as such, so that it can be said.
#[derive(Clone, Debug)]
pub struct Toolbox {
  /// `None` where there are no iOS simulators, which is everywhere but macOS.
  pub simctl: Option<Simctl>,
  /// The Android SDK, or why it cannot be used.
  pub android: Result<Android, String>,
  /// The program that touches a simulator, while it is installed.
  pub axe: Option<Axe>,
}

/// An iOS simulator of this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IosEntry {
  /// The UDID.
  pub id: String,
  pub name: String,
  /// The system it runs, such as `iOS 18.0`.
  pub runtime: String,
  pub booted: bool,
}

impl Toolbox {
  /// What this computer has now. It only looks for files, so it is cheap to ask again after something was installed.
  pub fn system() -> Toolbox {
    Toolbox { simctl: cfg!(target_os = "macos").then(Simctl::default), android: Android::find(), axe: Axe::find() }
  }
}

impl Simctl {
  /// The iOS simulators that can be started, by system and name.
  pub fn devices(&self) -> Result<Vec<IosEntry>, String> {
    let answer = self.run(&["list", "devices", "available", "--json"], SHORT, "Could not list the simulators")?;
    let answer: serde_json::Value = serde_json::from_str(&answer).map_err(|error| format!("Could not list the simulators: {error}"))?;
    let mut found = Vec::new();
    for (runtime, devices) in answer["devices"].as_object().into_iter().flatten() {
      // Watches, televisions and headsets are listed as well and are not shown.
      let Some(version) = runtime.strip_prefix("com.apple.CoreSimulator.SimRuntime.iOS-") else { continue };
      for device in devices.as_array().into_iter().flatten() {
        let (Some(id), Some(name)) = (device["udid"].as_str(), device["name"].as_str()) else { continue };
        let runtime = format!("iOS {}", version.replace('-', "."));
        found.push(IosEntry { id: id.to_owned(), name: name.to_owned(), runtime, booted: device["state"].as_str() == Some("Booted") });
      }
    }
    found.sort_by(|a, b| (&b.runtime, &a.name).cmp(&(&a.runtime, &b.name)));
    Ok(found)
  }
}

impl Android {
  /// The names of the virtual devices that are defined.
  pub fn virtual_devices(&self) -> Result<Vec<String>, String> {
    let bytes =
      within(Command::new(&self.emulator).arg("-list-avds"), SHORT, None).map_err(|error| format!("Could not list the Android devices: {error}"))?;
    let listing = String::from_utf8_lossy(&bytes);
    // The emulator also prints notes among the names, which have spaces or start with a level.
    let names = listing.lines().map(str::trim).filter(|line| super::android::check_name(line).is_ok());
    Ok(names.map(str::to_owned).collect())
  }

  /// The id a virtual device is named by.
  pub fn device_id(name: &str) -> String {
    format!("{ANDROID_PREFIX}{name}")
  }
}
