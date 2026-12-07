//! Apple simulator discovery and launch.

use serde_json::{json, Value};

/// Boot an available iOS device and open Apple's Simulator application.
pub(super) fn open_simulator(id: &str) -> Result<(), String> {
  #[cfg(target_os = "macos")]
  {
    // Only a currently available device can be passed to the fixed simulator commands.
    let devices = simulator_devices()?;
    let device = devices
      .as_array()
      .and_then(|devices| devices.iter().find(|device| device["id"].as_str() == Some(id)))
      .ok_or("This simulator is no longer available. Refresh the device list.")?;
    // Resolve the Simulator bundle from the Xcode that supplies simctl, even if Launch Services has never registered it.
    let tool = std::process::Command::new("xcrun")
      .args(["--find", "simctl"])
      .output()
      .map_err(|error| format!("Could not locate Xcode Simulator tools: {error}"))?;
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
    if device["state"].as_str() != Some("Booted") {
      let output = std::process::Command::new("xcrun")
        .args(["simctl", "boot", id])
        .output()
        .map_err(|error| format!("Could not start the simulator: {error}"))?;
      if !output.status.success() {
        return Err(format!("Could not start the simulator: {}", String::from_utf8_lossy(&output.stderr).trim()));
      }
    }
    // Device Hub opens the selected device by URL and needs a newly booted device to be ready first.
    let mut open = std::process::Command::new("open");
    if uses_device_hub {
      if device["state"].as_str() != Some("Booted") {
        let ready = std::process::Command::new("xcrun")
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

/// List available iOS devices through Apple's simulator tool on a background extension worker.
pub(super) fn simulator_devices() -> Result<Value, String> {
  #[cfg(target_os = "macos")]
  {
    // The command and arguments are fixed by the host, not supplied by the extension.
    let output = std::process::Command::new("xcrun")
      .args(["simctl", "list", "devices", "available", "--json"])
      .output()
      .map_err(|error| format!("Could not run Xcode Simulator tools: {error}"))?;
    if !output.status.success() {
      return Err(format!("Could not list simulators: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    let value: Value = serde_json::from_slice(&output.stdout).map_err(|error| format!("Invalid simulator device list: {error}"))?;
    let mut devices = Vec::new();
    if let Some(runtimes) = value.get("devices").and_then(Value::as_object) {
      for (runtime, entries) in runtimes {
        if !runtime.starts_with("com.apple.CoreSimulator.SimRuntime.iOS-") {
          continue;
        }
        for device in entries.as_array().into_iter().flatten() {
          if device.get("isAvailable").and_then(Value::as_bool) != Some(true) {
            continue;
          }
          if let (Some(id), Some(name), Some(state)) =
            (device.get("udid").and_then(Value::as_str), device.get("name").and_then(Value::as_str), device.get("state").and_then(Value::as_str))
          {
            devices.push(json!({"id": id, "name": name, "state": state, "runtime": runtime}));
          }
        }
      }
    }
    Ok(Value::Array(devices))
  }
  #[cfg(not(target_os = "macos"))]
  {
    Err("iOS Simulator requires macOS and Xcode.".into())
  }
}
