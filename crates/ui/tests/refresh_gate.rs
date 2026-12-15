//! Checks that a burst of refresh requests becomes one follow-up read.

use ws_ui::refresh_gate::RefreshGate;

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
