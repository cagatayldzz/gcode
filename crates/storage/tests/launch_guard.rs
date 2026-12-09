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

/// An invalid marker from this build must still trigger safe start.
#[test]
fn an_unreadable_marker_counts_as_one_failure() {
  let dir = tempfile::tempdir().unwrap();
  std::fs::write(dir.path().join(if cfg!(debug_assertions) { "launching-dev" } else { "launching" }), "garbage").unwrap();
  assert!(begin_launch_in(dir.path(), false).safe);
}
/// Starting and finishing one build must leave the other build's launch guard alone.
#[test]
fn development_and_installed_builds_use_separate_markers() {
  let dir = tempfile::tempdir().unwrap();
  let other = dir.path().join(if cfg!(debug_assertions) { "launching" } else { "launching-dev" });
  std::fs::write(&other, "1").unwrap();

  assert!(!begin_launch_in(dir.path(), false).safe);
  finish_launch_in(dir.path());
  assert_eq!(std::fs::read_to_string(other).unwrap(), "1");
}
