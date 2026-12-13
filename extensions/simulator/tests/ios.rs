//! Verifies iOS deletion with a stand-in for Xcode, without modifying any real simulator.
#![cfg(target_os = "macos")]

use ws_simulator::ios;

use std::{fs, os::unix::fs::PermissionsExt};

/// Check that only a known, shut-down iOS device can reach the delete command.
#[test]
fn ios_deletion_targets_only_the_confirmed_stopped_device() {
  let scratch = tempfile::tempdir().unwrap();
  let tool = scratch.path().join("xcrun");
  let id = "AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE";
  let state = scratch.path().join("state");
  let deleted = scratch.path().join("deleted");
  fs::write(&state, "Booted").unwrap();
  fs::write(
    &tool,
    format!(
      r#"#!/bin/sh
root=$(dirname "$0")
case "$*" in
  "simctl list devices available --json")
    printf '{{"devices":{{"com.apple.CoreSimulator.SimRuntime.iOS-27-0":[{{"udid":"{id}","name":"Test device","state":"%s","isAvailable":true}}]}}}}\n' "$(cat "$root/state")"
    ;;
  "simctl delete {id}") printf '%s\n' "$3" > "$root/deleted" ;;
  *) exit 9 ;;
esac
"#
    ),
  )
  .unwrap();
  fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();

  assert!(ios::delete_with(&tool, "all").is_err());
  assert!(ios::delete_with(&tool, "00000000-0000-0000-0000-000000000000").is_err());
  assert!(ios::delete_with(&tool, id).unwrap_err().contains("Shut down"));
  assert!(!deleted.exists());

  fs::write(&state, "Shutdown").unwrap();
  ios::delete_with(&tool, id).unwrap();
  assert_eq!(fs::read_to_string(deleted).unwrap().trim(), id);
}

/// Only iOS runtimes of the minimum version or newer are offered; older ones and other Apple platforms are not.
#[test]
fn only_ios_runtimes_from_the_minimum_version_are_offered() {
  let runtime = |name: &str| format!("com.apple.CoreSimulator.SimRuntime.{name}");
  assert_eq!(ios::MIN_IOS_VERSION, 17);
  assert_eq!(ios::runtime_major(&runtime("iOS-18-0")), Some(18));
  assert_eq!(ios::runtime_major(&runtime("watchOS-11-0")), None);
  assert!(ios::is_supported_runtime(&runtime("iOS-17-0")));
  assert!(ios::is_supported_runtime(&runtime("iOS-27-0")));
  assert!(!ios::is_supported_runtime(&runtime("iOS-16-4")));
  assert!(!ios::is_supported_runtime(&runtime("tvOS-18-0")));
  assert!(!ios::is_supported_runtime("iOS-18-0"));
}
