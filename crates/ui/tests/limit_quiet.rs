//! Checks that a used up limit is announced once until it starts over.

use ws_ui::limit_quiet::LimitQuiet;

#[test]
fn an_account_is_announced_again_only_after_its_limit_starts_over() {
  let mut quiet = LimitQuiet::default();
  assert!(quiet.announce("work", Some(2_000), 1_000));
  assert!(!quiet.announce("work", Some(2_000), 1_999));
  assert!(quiet.announce("home", Some(2_000), 1_999), "each account is told about on its own");
  assert!(quiet.announce("work", Some(9_000), 2_000));
}

#[test]
fn a_limit_without_a_reset_time_stays_quiet_for_five_hours() {
  let mut quiet = LimitQuiet::default();
  assert!(quiet.announce("work", None, 1_000));
  assert!(!quiet.announce("work", None, 1_000 + 5 * 60 * 60 - 1));
  assert!(quiet.announce("work", Some(1), 1_000 + 5 * 60 * 60));
}
