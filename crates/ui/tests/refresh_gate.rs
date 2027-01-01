//! Checks that a burst of refresh requests becomes one follow-up read.

use std::{
  path::Path,
  process::Command,
  time::{Duration, Instant},
};
use ws_ui::refresh_gate::{badge_hold, full_read_due, watch_plan, ChangeThrottle, RefreshGate, WatchPlan, FALLBACK_AGE, RETURN_AGE};

#[test]
fn requests_during_a_read_become_one_follow_up() {
  let mut gate = RefreshGate::<&str>::new();
  assert!(gate.request(None));
  for _ in 0..50 {
    assert!(!gate.request(None));
  }
  assert!(gate.is_running());
  assert_eq!(gate.finish(), Some(None));
  // The follow-up is the one read in flight now; nothing else is queued behind it.
  assert!(gate.is_running());
  assert_eq!(gate.finish(), None);
  assert!(!gate.is_running());
  assert!(gate.request(None));
}

#[test]
fn the_newest_payload_survives_later_requests_without_one() {
  let mut gate = RefreshGate::new();
  assert!(gate.request(None));
  assert!(!gate.request(Some("first")));
  assert!(!gate.request(Some("second")));
  assert!(!gate.request(None));
  assert_eq!(gate.finish(), Some(Some("second")));
}

#[test]
fn a_stream_of_changes_is_read_rarely_and_once_after_it_stops() {
  let mut throttle = ChangeThrottle::default();
  let start = Instant::now();
  let at = |round: u64| start + Duration::from_millis(300 * round);
  // A change after a quiet time is read at once.
  assert!(throttle.poll(true, at(0)));
  // Twelve seconds of writing, one look every 300 ms.
  let reads = (1..40).filter(|round| throttle.poll(true, at(*round))).count();
  assert!((4..=6).contains(&reads), "{reads}");
  assert!(!throttle.poll(false, at(40)));
  assert!(throttle.poll(false, at(42)), "the last changes are shown after the writing stops");
  assert!(!throttle.poll(false, at(80)));
}

/// Runs Git for a test's setup.
fn git(dir: &Path, arguments: &[&str]) {
  let status = Command::new("git")
    .arg("-C")
    .arg(dir)
    .args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"])
    .args(arguments)
    .output()
    .unwrap()
    .status;
  assert!(status.success(), "git {arguments:?}");
}

#[test]
fn a_repository_folder_needs_nothing_more_and_a_subfolder_needs_the_working_tree() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  std::fs::create_dir(root.join("inside")).unwrap();
  assert_eq!(watch_plan(&root.join("inside"), &[], None), Some(WatchPlan::default()), "without a repository there is nothing to miss");
  git(&root, &["init"]);
  assert_eq!(watch_plan(&root, &[], None), Some(WatchPlan::default()));
  let plan = watch_plan(&root.join("inside"), &[], None).unwrap();
  assert_eq!(plan, WatchPlan { folders: vec![root.clone()], git_folders: Vec::new() });
  assert_eq!(watch_plan(&root.join("inside"), &[], Some(&root)), None, "a repository of the whole home folder is not watched");
}

#[test]
fn a_linked_worktree_and_an_added_folder_are_watched_where_their_files_are() {
  let folder = tempfile::tempdir().unwrap();
  let base = folder.path().canonicalize().unwrap();
  let (main, linked, other) = (base.join("main"), base.join("linked"), base.join("other"));
  std::fs::create_dir(&main).unwrap();
  std::fs::create_dir(&other).unwrap();
  git(&main, &["init"]);
  git(&main, &["commit", "--allow-empty", "-m", "start"]);
  git(&main, &["worktree", "add", linked.to_str().unwrap()]);
  let plan = watch_plan(&linked, std::slice::from_ref(&other), None).unwrap();
  assert_eq!(plan.folders, [other]);
  assert_eq!(plan.git_folders, [(main.join(".git"), main.join(".git/worktrees/linked"))]);
}

#[test]
fn a_watched_repository_is_walked_again_only_when_the_last_walk_is_old() {
  let recent = Some(Duration::from_secs(10));
  assert!(!full_read_due(true, recent, RETURN_AGE));
  assert!(!full_read_due(true, recent, FALLBACK_AGE));
  // What the events leave out is still found.
  assert!(full_read_due(true, Some(RETURN_AGE), RETURN_AGE));
  assert!(full_read_due(true, Some(FALLBACK_AGE), FALLBACK_AGE));
  assert!(full_read_due(true, None, FALLBACK_AGE), "never read");
}

#[test]
fn without_events_every_routine_refresh_walks() {
  assert!(full_read_due(false, Some(Duration::ZERO), FALLBACK_AGE));
}

#[test]
fn only_a_badge_that_is_slow_to_read_is_held_back() {
  let every = Duration::from_secs(10);
  assert_eq!(badge_hold(Duration::from_millis(90), every), None);
  assert_eq!(badge_hold(Duration::from_secs(2), every), Some(Duration::from_secs(40)));
  assert_eq!(badge_hold(Duration::from_secs(60), every), Some(Duration::from_secs(120)), "never older than two minutes");
}
