//! Checks that a launch that never finished makes the next one start in safe mode, and that finishing clears it.

use ws_storage::{begin_launch_in, finish_launch_in};

#[test]
fn a_first_launch_starts_normally() {
  let dir = tempfile::tempdir().unwrap();
  let outcome = begin_launch_in(dir.path(), false);
  assert!(!outcome.safe && outcome.failures == 0 && !outcome.forced);
}

#[test]
fn a_launch_that_never_finished_makes_the_next_one_safe() {
  let dir = tempfile::tempdir().unwrap();
  begin_launch_in(dir.path(), false);
  let outcome = begin_launch_in(dir.path(), false);
  assert!(outcome.safe && outcome.failures == 1 && !outcome.forced);
  // Another failure in a row is counted.
  assert_eq!(begin_launch_in(dir.path(), false).failures, 2);
}

#[test]
fn a_finished_launch_leaves_the_next_one_normal() {
  let dir = tempfile::tempdir().unwrap();
  begin_launch_in(dir.path(), false);
  finish_launch_in(dir.path());
  assert!(!begin_launch_in(dir.path(), false).safe);
}

#[test]
fn safe_mode_can_be_asked_for() {
  let dir = tempfile::tempdir().unwrap();
  let outcome = begin_launch_in(dir.path(), true);
  assert!(outcome.safe && outcome.forced && outcome.failures == 0);
}

#[test]
fn an_unreadable_marker_counts_as_one_failure() {
  let dir = tempfile::tempdir().unwrap();
  std::fs::write(dir.path().join("launching"), "garbage").unwrap();
  assert!(begin_launch_in(dir.path(), false).safe);
}
