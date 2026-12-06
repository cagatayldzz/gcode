//! Validate Android virtual-device discovery and argument restrictions with a fake SDK tool.

#[path = "../src/android_simulator.rs"]
#[allow(dead_code)]
mod android_simulator;

/// Reject unavailable and option-like names before starting the emulator.
#[cfg(unix)]
#[test]
fn android_emulator_lists_devices_and_rejects_unknown_names() {
  use std::os::unix::fs::PermissionsExt;
  let temporary = tempfile::tempdir().unwrap();
  let executable = temporary.path().join("emulator");
  std::fs::write(&executable, "#!/bin/sh\nif [ \"$1\" = -list-avds ]; then printf 'Pixel_API_35\\n-test\\n'; else exit 0; fi\n").unwrap();
  std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
  assert_eq!(android_simulator::devices(&executable).unwrap(), ["Pixel_API_35", "-test"]);
  assert!(android_simulator::open(&executable, "unknown").is_err());
  assert!(android_simulator::open(&executable, "-test").is_err());
  assert!(android_simulator::open(&executable, "Pixel_API_35").is_ok());
}
