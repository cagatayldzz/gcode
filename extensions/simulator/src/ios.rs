//! Apple simulator discovery, launch, and deletion, through the `simctl` tool of the active Xcode.

#[cfg(target_os = "macos")]
use serde_json::Value;
#[cfg(target_os = "macos")]
use std::process::Command;

/// The oldest iOS version whose simulators are offered; devices on older runtimes are left out of the list.
pub const MIN_IOS_VERSION: u32 = 17;

/// The major version of an iOS runtime identifier such as `com.apple.CoreSimulator.SimRuntime.iOS-18-0`; `None` for any other platform.
pub fn runtime_major(runtime: &str) -> Option<u32> {
  runtime.strip_prefix("com.apple.CoreSimulator.SimRuntime.iOS-")?.split('-').next()?.parse().ok()
}

/// Whether simulators of this runtime are offered: an iOS runtime of at least [`MIN_IOS_VERSION`].
pub fn is_supported_runtime(runtime: &str) -> bool {
  runtime_major(runtime).is_some_and(|major| major >= MIN_IOS_VERSION)
}

/// An iOS device that Xcode lists as available.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IosDevice {
  /// The UDID that `simctl` takes.
  pub id: String,
  pub name: String,
  /// `Booted`, `Shutdown` and so on, as `simctl` words it.
  pub state: String,
  /// The runtime identifier, such as `com.apple.CoreSimulator.SimRuntime.iOS-18-0`.
  pub runtime: String,
}

impl IosDevice {
  /// The runtime as people say it: `iOS 18.0`.
  pub fn runtime_label(&self) -> String {
    self.runtime.replace("com.apple.CoreSimulator.SimRuntime.iOS-", "iOS ").replace('-', ".")
  }
}

/// Boot an available iOS device and open Apple's Simulator application.
pub fn open_simulator(id: &str) -> Result<(), String> {
  #[cfg(target_os = "macos")]
  {
    // Only a currently available device can be passed to the fixed simulator commands.
    let device =
      simulator_devices()?.into_iter().find(|device| device.id == id).ok_or("This simulator is no longer available. Refresh the device list.")?;
    // Resolve the Simulator bundle from the Xcode that supplies simctl, even if Launch Services has never registered it.
    let tool =
      Command::new("xcrun").args(["--find", "simctl"]).output().map_err(|error| format!("Could not locate Xcode Simulator tools: {error}"))?;
    if !tool.status.success() {
      return Err(format!("Could not locate Xcode Simulator tools: {}", String::from_utf8_lossy(&tool.stderr).trim()));
    }
    let tool_path = String::from_utf8_lossy(&tool.stdout);
    let developer = std::path::Path::new(tool_path.trim()).ancestors().nth(3).ok_or("Could not locate the active Xcode developer directory.")?;
    let device_hub = developer.join("../Applications/DeviceHub.app");
    let simulator = developer.join("Applications/Simulator.app");
    let uses_device_hub = device_hub.is_dir();
    if !uses_device_hub && !simulator.is_dir() {
      return Err("Device Hub or Simulator is missing from the active Xcode. Select a full Xcode installation and try again.".into());
    }
    let booted = device.state == "Booted";
    if !booted {
      let output = Command::new("xcrun").args(["simctl", "boot", id]).output().map_err(|error| format!("Could not start the simulator: {error}"))?;
      if !output.status.success() {
        return Err(format!("Could not start the simulator: {}", String::from_utf8_lossy(&output.stderr).trim()));
      }
    }
    // Device Hub opens the selected device by URL and needs a newly booted device to be ready first.
    let mut open = Command::new("open");
    if uses_device_hub {
      if !booted {
        let ready = Command::new("xcrun")
          .args(["simctl", "bootstatus", id])
          .output()
          .map_err(|error| format!("Could not wait for the simulator to boot: {error}"))?;
        if !ready.status.success() {
          return Err(format!("Could not wait for the simulator to boot: {}", String::from_utf8_lossy(&ready.stderr).trim()));
        }
      }
      open.arg("-a").arg(device_hub).arg(format!("devices://device/open?id={id}"));
    } else {
      open.arg("-a").arg(simulator).args(["--args", "-CurrentDeviceUDID", id]);
    }
    let output = open.output().map_err(|error| format!("Could not open the iOS simulator: {error}"))?;
    if !output.status.success() {
      return Err(format!("Could not open the iOS simulator: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    Ok(())
  }
  #[cfg(not(target_os = "macos"))]
  {
    let _ = id;
    Err("iOS Simulator requires macOS and Xcode.".into())
  }
}

/// List available iOS devices through Apple's simulator tool.
pub fn simulator_devices() -> Result<Vec<IosDevice>, String> {
  #[cfg(target_os = "macos")]
  {
    list_devices(std::path::Path::new("xcrun"))
  }
  #[cfg(not(target_os = "macos"))]
  {
    Err("iOS Simulator requires macOS and Xcode.".into())
  }
}

/// Accept only a simulator UDID, excluding simctl selectors such as `all` and `unavailable`.
pub fn is_device_id(id: &str) -> bool {
  id.len() == 36
    && id.bytes().enumerate().all(|(index, byte)| if matches!(index, 8 | 13 | 18 | 23) { byte == b'-' } else { byte.is_ascii_hexdigit() })
}

/// Delete a stopped iOS simulator through the same Xcode tool that lists it.
pub fn delete(id: &str) -> Result<(), String> {
  #[cfg(target_os = "macos")]
  {
    delete_with(std::path::Path::new("xcrun"), id)
  }
  #[cfg(not(target_os = "macos"))]
  {
    let _ = id;
    Err("iOS Simulator requires macOS and Xcode.".into())
  }
}

/// Recheck the device just before deletion, since its state can change while confirmation is open.
#[cfg(target_os = "macos")]
pub fn delete_with(xcrun: &std::path::Path, id: &str) -> Result<(), String> {
  let missing = "This iOS simulator is no longer available. Refresh the device list.";
  if !is_device_id(id) {
    return Err(missing.into());
  }
  let device = list_devices(xcrun)?.into_iter().find(|device| device.id == id).ok_or(missing)?;
  if device.state != "Shutdown" {
    return Err("Shut down this iOS simulator before deleting it.".into());
  }
  // Pass the confirmed UDID as one argument so only that simulator can be removed.
  let output = Command::new(xcrun).args(["simctl", "delete", id]).output().map_err(|error| format!("Could not delete the iOS simulator: {error}"))?;
  if !output.status.success() {
    return Err(format!("Could not delete the iOS simulator: {}", String::from_utf8_lossy(&output.stderr).trim()));
  }
  Ok(())
}

/// Read available iOS devices without including devices from other Apple platforms.
#[cfg(target_os = "macos")]
fn list_devices(xcrun: &std::path::Path) -> Result<Vec<IosDevice>, String> {
  // The command and arguments are fixed by the extension, not supplied by the interface.
  let output = Command::new(xcrun)
    .args(["simctl", "list", "devices", "available", "--json"])
    .output()
    .map_err(|error| format!("Could not run Xcode Simulator tools: {error}"))?;
  if !output.status.success() {
    return Err(format!("Could not list simulators: {}", String::from_utf8_lossy(&output.stderr).trim()));
  }
  let value: Value = serde_json::from_slice(&output.stdout).map_err(|error| format!("Invalid simulator device list: {error}"))?;
  let mut devices = Vec::new();
  for (runtime, entries) in value.get("devices").and_then(Value::as_object).into_iter().flatten() {
    // Other Apple platforms and iOS versions older than the minimum are not offered.
    if !is_supported_runtime(runtime) {
      continue;
    }
    for device in entries.as_array().into_iter().flatten().filter(|device| device["isAvailable"].as_bool() == Some(true)) {
      if let (Some(id), Some(name), Some(state)) = (device["udid"].as_str(), device["name"].as_str(), device["state"].as_str()) {
        devices.push(IosDevice { id: id.into(), name: name.into(), state: state.into(), runtime: runtime.clone() });
      }
    }
  }
  Ok(devices)
}
