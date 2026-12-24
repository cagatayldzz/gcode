//! Installing, links and recording, against stand-ins for `adb`, the APK analyzer and `xcrun simctl`.

#![cfg(unix)]

use std::{
  fs,
  path::{Path, PathBuf},
};
use ws_devices::{check_link, Android, Simctl};

const ID: &str = "B2251B5D-9F9A-4F8D-B892-BE37AAD9AC2A";

/// A file of the stand-ins.
fn fixture(name: &str) -> PathBuf {
  Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

/// An SDK folder holding the stand-ins as links, and the tools that use them.
fn sdk() -> (tempfile::TempDir, Android) {
  let folder = tempfile::tempdir().unwrap();
  let tools = folder.path().join("platform-tools");
  let analyzer = folder.path().join("cmdline-tools/latest/bin");
  fs::create_dir_all(&tools).unwrap();
  fs::create_dir_all(&analyzer).unwrap();
  std::os::unix::fs::symlink(fixture("adb-tools.sh"), tools.join("adb")).unwrap();
  std::os::unix::fs::symlink(fixture("apkanalyzer.sh"), analyzer.join("apkanalyzer")).unwrap();
  let android = Android::at(tools.join("adb"), folder.path().join("emulator"), None);
  (folder, android)
}

/// What the stand-in `adb` was asked.
fn asked(sdk: &Path) -> Vec<String> {
  fs::read_to_string(sdk.join("platform-tools/log")).unwrap_or_default().lines().map(str::to_owned).collect()
}

#[test]
fn links_need_a_scheme_and_no_spaces() {
  for good in ["myapp://item/1", "https://example.com/?a=1&b=2", "mailto:someone@example.com"] {
    assert!(check_link(good).is_ok(), "{good}");
  }
  for bad in ["", "example.com", "://x", "-d:x", "my app://x", "myapp://a b", "myapp://a\nb"] {
    assert!(check_link(bad).is_err(), "{bad:?}");
  }
}

#[test]
fn an_apk_is_installed_and_opened() {
  let (folder, android) = sdk();
  let apk = folder.path().join("app.apk");
  fs::write(&apk, "").unwrap();
  assert_eq!(android.install("emulator-5554", &apk).unwrap(), "The app was installed and opened.");
  let asked = asked(folder.path());
  assert_eq!(asked[0], format!("-s emulator-5554 install -r {}", apk.display()));
  assert!(asked[1].contains("monkey -p com.example.app "), "{asked:?}");
  assert!(android.install("emulator-5554", &folder.path().join("missing.apk")).is_err());
}

#[test]
fn a_link_is_one_word_for_the_device_and_an_unhandled_one_is_reported() {
  let (folder, android) = sdk();
  android.open_link("emulator-5554", "myapp://a?b=1&c='2';ls").unwrap();
  assert!(asked(folder.path())[0].ends_with(r"-d 'myapp://a?b=1&c='\''2'\'';ls' 2>&1"), "{:?}", asked(folder.path()));
  assert!(android.open_link("emulator-5554", "unknown://x").unwrap_err().contains("unable to resolve"));
}

#[test]
fn an_android_recording_is_fetched_and_removed_from_the_device() {
  let (folder, android) = sdk();
  let video = android.record("emulator-5554", folder.path()).unwrap().finish().unwrap();
  assert_eq!(fs::read(video).unwrap(), b"video");
  assert!(asked(folder.path()).iter().any(|line| line.contains("shell rm /sdcard/")), "{:?}", asked(folder.path()));
}

#[test]
fn a_simulator_recording_is_the_file_the_tool_wrote() {
  let folder = tempfile::tempdir().unwrap();
  // The stand-in logs to the file this variable names; no other test of this file reads it.
  std::env::set_var("FAKE_LOG", folder.path().join("log"));
  let tool = Simctl::with_program(fixture("xcrun"));
  tool.open_link(ID, "myapp://start").unwrap();
  let recording = tool.record(ID, folder.path()).unwrap();
  // The stand-in writes its file at once; an interrupt before that would leave none.
  let file = folder.path().join(format!("{ID}.mp4"));
  for _ in 0..500 {
    if fs::metadata(&file).is_ok_and(|metadata| metadata.len() > 0) {
      break;
    }
    std::thread::sleep(std::time::Duration::from_millis(10));
  }
  assert!(recording.finish().unwrap().is_file());
}

#[test]
fn the_log_of_a_device_is_followed_with_a_fixed_command() {
  let (folder, android) = sdk();
  let (program, args) = android.log_command("emulator-5554");
  assert_eq!(program, folder.path().join("platform-tools/adb").to_string_lossy());
  assert_eq!(args, ["-s", "emulator-5554", "logcat", "-v", "color", "-T", "200"]);
  let simctl = Simctl::with_program("xcrun");
  assert_eq!(simctl.log_command(ID).unwrap().1, ["simctl", "spawn", ID, "log", "stream", "--style", "compact"]);
  assert!(simctl.log_command("--all").is_err());
}
