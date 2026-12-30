//! Checks when a development build cleans the build output of its source tree.

use std::{
  fs,
  time::{Duration, SystemTime},
};

/// Development launches can clean the tree again after the hourly interval.
#[cfg(unix)]
#[test]
fn a_cleanup_is_limited_to_once_an_hour() {
  let root = tempfile::tempdir().unwrap();
  assert!(ws_app::build_cleanup::prune_when_due(root.path()).is_none(), "there is nothing to clean without the script and the output");
  fs::create_dir_all(root.path().join("scripts/build")).unwrap();
  fs::create_dir(root.path().join("target")).unwrap();
  fs::write(root.path().join("scripts/build/prune-target.sh"), include_str!("fixtures/record_target.sh")).unwrap();

  let mut child = ws_app::build_cleanup::prune_when_due(root.path()).expect("the first cleanup starts");
  assert!(child.wait().unwrap().success());
  assert!(root.path().join("target/cleaned").is_file(), "the script was given the output folder");
  assert!(ws_app::build_cleanup::prune_when_due(root.path()).is_none(), "the next start within the hour does not clean again");

  // Age the stamp past one hour and check that the next development launch starts cleanup again.
  let last_cleanup = SystemTime::now() - Duration::from_secs(2 * 60 * 60);
  let stamp = fs::File::options().write(true).open(root.path().join("target/.last-prune")).unwrap();
  stamp.set_times(fs::FileTimes::new().set_modified(last_cleanup)).unwrap();
  let mut child = ws_app::build_cleanup::prune_when_due(root.path()).expect("cleanup starts again after the interval");
  assert!(child.wait().unwrap().success());
}
