//! Starting and stopping Android virtual devices, against stand-ins for the emulator and `adb`.

#![cfg(unix)]

use std::{
  cell::RefCell,
  fs,
  path::{Path, PathBuf},
  time::Duration,
};
use ws_devices::{Android, Boot, CancelToken, CANCELLED};

/// An SDK folder with the given stand-ins, as links: Linux refuses to run a file another test may still hold open for writing.
fn sdk(emulator: &str) -> (tempfile::TempDir, Android, PathBuf) {
  let folder = tempfile::tempdir().unwrap();
  let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
  let program = folder.path().join("emulator");
  std::os::unix::fs::symlink(fixtures.join(emulator), &program).unwrap();
  std::os::unix::fs::symlink(fixtures.join("adb-devices.sh"), folder.path().join("adb")).unwrap();
  let android = Android::at(folder.path().join("adb"), program.clone(), Some(folder.path().join("avd")));
  (folder, android, program)
}

/// A start with a short time limit.
fn boot() -> Boot {
  Boot { arguments: Vec::new(), limit: Duration::from_secs(20), stop_when_late: true }
}

#[test]
fn a_failed_start_tells_the_emulators_reason() {
  let (_folder, android, _) = sdk("emulator-fails.sh");
  let error = android.boot("Broken", &boot(), &CancelToken::default(), &|_| {}).unwrap_err();
  assert!(error.contains("The disk image is missing."), "{error}");
  assert!(!error.contains("INFO"), "{error}");
}

#[test]
fn a_running_device_is_used_and_not_started_again() {
  let (folder, android, program) = sdk("emulator-waits.sh");
  fs::write(folder.path().join("name"), "Running\n").unwrap();
  let steps = RefCell::new(Vec::new());
  let serial = android.boot("Running", &boot(), &CancelToken::default(), &|step| steps.borrow_mut().push(step.to_owned())).unwrap();
  assert_eq!(serial.as_deref(), Some("emulator-5554"));
  assert!(!program.with_extension("started").exists() && !folder.path().join("emulator.started").exists());
  assert!(steps.borrow()[0].contains("already running"));
}

/// An emulator that only holds its lock is on its way up: `adb` does not know it yet.
#[test]
fn a_device_that_holds_its_lock_is_running() {
  let (folder, android, _) = sdk("emulator-waits.sh");
  let avd = folder.path().join("avd/Locked.avd");
  fs::create_dir_all(&avd).unwrap();
  fs::write(avd.join("hardware-qemu.ini.lock"), std::process::id().to_string()).unwrap();
  assert!(android.is_running("Locked"));
  // A lock left by a process that is gone says nothing.
  fs::write(avd.join("hardware-qemu.ini.lock"), "999999999").unwrap();
  assert!(!android.is_running("Locked"));
}

#[test]
fn a_cancelled_start_ends_the_emulator_it_launched() {
  let (_folder, android, _) = sdk("emulator-waits.sh");
  let cancel = CancelToken::default();
  let error = android.boot("Cancelled", &boot(), &cancel, &|_| cancel.cancel()).unwrap_err();
  assert_eq!(error, CANCELLED);
  // The emulator is collected shortly after it was ended.
  for _ in 0..100 {
    if !android.is_running("Cancelled") {
      return;
    }
    std::thread::sleep(Duration::from_millis(50));
  }
  panic!("the emulator still runs");
}

#[test]
fn stopping_waits_until_the_device_is_gone() {
  let (folder, android, _) = sdk("emulator-waits.sh");
  fs::write(folder.path().join("name"), "Stopped\n").unwrap();
  assert_eq!(android.running_names(), ["Stopped"]);
  android.stop_named("Stopped", &CancelToken::default()).unwrap();
  assert!(android.running_names().is_empty());
  assert!(android.stop_named("Stopped", &CancelToken::default()).is_err());
}
