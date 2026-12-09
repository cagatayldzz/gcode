//! Verifies iOS deletion with a stand-in for Xcode, without modifying any real simulator.
#![cfg(target_os = "macos")]

#[allow(dead_code)]
#[path = "../../../extensions/simulator/native/ios.rs"]
mod ios;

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
