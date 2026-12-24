//! Checks that a burst of refresh requests becomes one follow-up read.

use std::time::{Duration, Instant};
use ws_ui::refresh_gate::{events_cover_repository, ChangeThrottle, RefreshGate};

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

#[test]
fn file_events_cover_a_folder_unless_its_repository_is_elsewhere() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path();
  std::fs::create_dir(root.join("inside")).unwrap();
  assert!(events_cover_repository(&root.join("inside")), "without a repository there is nothing to miss");
  std::fs::create_dir(root.join(".git")).unwrap();
  assert!(events_cover_repository(root), "the Git folder is watched with the project");
  assert!(!events_cover_repository(&root.join("inside")), "the Git folder of the parent is not watched");
}
