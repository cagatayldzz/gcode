//! Validate Android virtual-device discovery and argument restrictions with a fake SDK tool.

#[path = "../native/android.rs"]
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

/// Wait for the selected AVD to finish booting even when another connected emulator is ready.
#[cfg(unix)]
#[test]
fn android_emulator_waits_for_the_requested_device() {
  use std::os::unix::fs::PermissionsExt;
  let sdk = tempfile::tempdir().unwrap();
  let emulator = sdk.path().join("emulator/emulator");
  let adb = sdk.path().join("platform-tools/adb");
  for (tool, source) in [
    (&emulator, "#!/bin/sh\nif [ \"$1\" = -list-avds ]; then echo Pixel_API_35; else exec sleep 5; fi\n"),
    (
      &adb,
      r#"#!/bin/sh
case "$*" in
  devices) printf 'emulator-5554\tdevice\nemulator-5556\tdevice\n';;
  '-s emulator-5554 emu avd name') echo Another_Device;;
  '-s emulator-5556 emu avd name') echo Pixel_API_35;;
  '-s emulator-5556 shell getprop sys.boot_completed')
    if [ -f "$0.probed" ]; then
      touch "$0.ready"
      echo 1
    else
      touch "$0.probed"
      echo 0
    fi;;
esac
"#,
    ),
  ] {
    std::fs::create_dir_all(tool.parent().unwrap()).unwrap();
    std::fs::write(tool, source).unwrap();
    std::fs::set_permissions(tool, std::fs::Permissions::from_mode(0o755)).unwrap();
  }
  android_simulator::open(&emulator, "Pixel_API_35").unwrap();
  assert!(adb.with_extension("ready").is_file());
}

/// Reject deletion while an AVD is running, then remove only the confirmed device through its SDK manager.
#[cfg(unix)]
#[test]
fn android_emulator_deletes_only_stopped_devices() {
  use std::os::unix::fs::PermissionsExt;
  let sdk = tempfile::tempdir().unwrap();
  let device = sdk.path().join("Pixel_API_35.avd");
  let other = sdk.path().join("Other.avd");
  std::fs::create_dir(&device).unwrap();
  std::fs::create_dir(&other).unwrap();
  let emulator = sdk.path().join("emulator/emulator");
  let manager = sdk.path().join("cmdline-tools/latest/bin/avdmanager");
  for (tool, source) in [
    (
      &emulator,
      r#"#!/bin/sh
[ -d "$(dirname "$0")/../Pixel_API_35.avd" ] && echo Pixel_API_35
echo Other
"#,
    ),
    (
      &manager,
      r#"#!/bin/sh
root="$(cd "$(dirname "$0")/../../.." && pwd)"
case "$*" in
  'list avd') printf '    Name: Pixel_API_35\n    Path: %s/Pixel_API_35.avd\n    Name: Other\n    Path: %s/Other.avd\n' "$root" "$root";;
  'delete avd --name Pixel_API_35') rmdir "$root/Pixel_API_35.avd";;
  *) exit 1;;
esac
"#,
    ),
  ] {
    std::fs::create_dir_all(tool.parent().unwrap()).unwrap();
    std::fs::write(tool, source).unwrap();
    std::fs::set_permissions(tool, std::fs::Permissions::from_mode(0o755)).unwrap();
  }
  let lock = device.join("hardware-qemu.ini.lock");
  std::fs::write(&lock, "").unwrap();
  assert!(android_simulator::delete(&emulator, "Pixel_API_35").unwrap_err().contains("Close the Android Emulator"));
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
  assert_eq!(android_simulator::display_arguments(home.path(), "Tiny"), ["-skin", "1080x2400", "-dpi-device", "420", "-no-snapshot-load"]);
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
