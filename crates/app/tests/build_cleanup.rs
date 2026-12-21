//! Checks when a development build cleans the build output of its source tree.

use std::fs;

/// The cleanup runs on the tree's `target` folder once, and not again the same day.
#[cfg(unix)]
#[test]
fn a_cleanup_runs_once_a_day() {
  let root = tempfile::tempdir().unwrap();
  assert!(ws_app::build_cleanup::prune_when_due(root.path()).is_none(), "there is nothing to clean without the script and the output");
  fs::create_dir_all(root.path().join("scripts/build")).unwrap();
  fs::create_dir(root.path().join("target")).unwrap();
  fs::write(root.path().join("scripts/build/prune-target.sh"), include_str!("fixtures/record_target.sh")).unwrap();

  let mut child = ws_app::build_cleanup::prune_when_due(root.path()).expect("the first cleanup starts");
  assert!(child.wait().unwrap().success());
  assert!(root.path().join("target/cleaned").is_file(), "the script was given the output folder");
  assert!(ws_app::build_cleanup::prune_when_due(root.path()).is_none(), "the next start the same day does not clean again");
}
