//! Validate Android virtual-device discovery and argument restrictions with a fake SDK tool.

use ws_simulator::android as android_simulator;

/// Put a fake SDK tool from `tests/fixtures` at `path`, as a link rather than a new file: Linux refuses to run a file that a
/// process started by another test may still hold open for writing ("Text file busy").
#[cfg(unix)]
fn link_tool(fixture: &str, path: &std::path::Path) {
  std::fs::create_dir_all(path.parent().unwrap()).unwrap();
  let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(fixture);
  std::os::unix::fs::symlink(source, path).unwrap();
}

/// Reject unavailable and option-like names before starting the emulator.
#[cfg(unix)]
#[test]
fn android_emulator_lists_devices_and_rejects_unknown_names() {
  let temporary = tempfile::tempdir().unwrap();
  let executable = temporary.path().join("emulator");
  link_tool("emulator-list.sh", &executable);
  assert_eq!(android_simulator::devices(&executable).unwrap(), ["Pixel_API_35", "-test"]);
  assert!(android_simulator::open(&executable, "unknown").is_err());
  assert!(android_simulator::open(&executable, "-test").is_err());
  assert!(android_simulator::open(&executable, "Pixel_API_35").is_ok());
}

/// Wait for the selected AVD to finish booting even when another connected emulator is ready.
#[cfg(unix)]
#[test]
fn android_emulator_waits_for_the_requested_device() {
  let sdk = tempfile::tempdir().unwrap();
  let emulator = sdk.path().join("emulator/emulator");
  let adb = sdk.path().join("platform-tools/adb");
  link_tool("emulator-boot.sh", &emulator);
  link_tool("adb.sh", &adb);
  android_simulator::open(&emulator, "Pixel_API_35").unwrap();
  assert!(adb.with_extension("ready").is_file());
}

/// Reject deletion while an AVD is running, then remove only the confirmed device through its SDK manager.
#[cfg(unix)]
#[test]
fn android_emulator_deletes_only_stopped_devices() {
  let sdk = tempfile::tempdir().unwrap();
  let device = sdk.path().join("Pixel_API_35.avd");
  let other = sdk.path().join("Other.avd");
  std::fs::create_dir(&device).unwrap();
  std::fs::create_dir(&other).unwrap();
  let emulator = sdk.path().join("emulator/emulator");
  let manager = sdk.path().join("cmdline-tools/latest/bin/avdmanager");
  link_tool("emulator-delete.sh", &emulator);
  link_tool("avdmanager.sh", &manager);
  let lock = device.join("hardware-qemu.ini.lock");
  std::fs::write(&lock, "").unwrap();
  let refused = android_simulator::delete(&emulator, "Pixel_API_35").unwrap_err();
  assert!(refused.contains("Close the Android Emulator"), "{refused}");
  assert!(device.exists());
  std::fs::remove_file(lock).unwrap();
  android_simulator::delete(&emulator, "Pixel_API_35").unwrap();
  assert!(!device.exists() && other.exists());
}

/// Give a device with a tiny screen a phone display and leave deliberately sized or unknown devices alone.
#[test]
fn android_emulator_enlarges_only_tiny_screens() {
  let home = tempfile::tempdir().unwrap();
  for (name, config) in [("Tiny", "hw.lcd.width = 320\nhw.lcd.height = 640\n"), ("Phone", "hw.lcd.width=1080\nhw.lcd.height=2400\n")] {
    let directory = home.path().join(format!("{name}.avd"));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("config.ini"), config).unwrap();
  }
  assert_eq!(android_simulator::display_arguments(home.path(), "Tiny"), ["-skin", "1080x2400", "-dpi-device", "420", "-no-snapshot"]);
  assert!(android_simulator::display_arguments(home.path(), "Phone").is_empty());
  assert!(android_simulator::display_arguments(home.path(), "Missing").is_empty());
}

/// Switch the virtual keyboard on without touching other settings, and do nothing for a device that has it.
#[test]
fn android_emulator_enables_the_virtual_keyboard() {
  let home = tempfile::tempdir().unwrap();
  let directory = home.path().join("Phone.avd");
  std::fs::create_dir_all(&directory).unwrap();
  std::fs::write(directory.join("config.ini"), "hw.keyboard=no\nhw.lcd.width=1080\n").unwrap();
  android_simulator::enable_keyboard(home.path(), "Phone").unwrap();
  assert_eq!(std::fs::read_to_string(directory.join("config.ini")).unwrap(), "hw.keyboard=yes\nhw.lcd.width=1080\n");
  // A device without the setting gets it added, and a device that has it stays as it is.
  std::fs::write(directory.join("config.ini"), "hw.lcd.width=1080\n").unwrap();
  android_simulator::enable_keyboard(home.path(), "Phone").unwrap();
  assert_eq!(std::fs::read_to_string(directory.join("config.ini")).unwrap(), "hw.lcd.width=1080\nhw.keyboard=yes\n");
  android_simulator::enable_keyboard(home.path(), "Phone").unwrap();
  assert_eq!(std::fs::read_to_string(directory.join("config.ini")).unwrap(), "hw.lcd.width=1080\nhw.keyboard=yes\n");
  assert!(android_simulator::enable_keyboard(home.path(), "Missing").is_err());
}

/// A start that fails tells the emulator's own reason.
#[cfg(unix)]
#[test]
fn android_emulator_tells_why_it_could_not_start() {
  let sdk = tempfile::tempdir().unwrap();
  let emulator = sdk.path().join("emulator/emulator");
  link_tool("emulator-fails.sh", &emulator);
  let error = android_simulator::open(&emulator, "Broken_Device").unwrap_err();
  assert!(error.contains("The disk image is missing."), "{error}");
}

/// A running device is not started a second time, and stopping it waits until it is gone.
#[cfg(unix)]
#[test]
fn android_emulator_does_not_start_twice_and_stops() {
  let sdk = tempfile::tempdir().unwrap();
  let emulator = sdk.path().join("emulator/emulator");
  link_tool("emulator-marks.sh", &emulator);
  link_tool("adb-running.sh", &sdk.path().join("platform-tools/adb"));
  android_simulator::open(&emulator, "Pixel_API_35").unwrap();
  assert!(!sdk.path().join("emulator/emulator.started").exists());
  assert_eq!(android_simulator::running(&emulator), ["Pixel_API_35"]);
  android_simulator::stop(&emulator, "Pixel_API_35").unwrap();
  assert!(android_simulator::running(&emulator).is_empty());
  assert!(android_simulator::stop(&emulator, "Pixel_API_35").is_err());
}
