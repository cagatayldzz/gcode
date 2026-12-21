//! The grouping and ages of the activity list.

use std::time::Duration;

#[path = "../src/activity_state.rs"]
mod activity_state;

use activity_state::{age, conversation_title, SessionState};

/// Attention wins over work, and work over having finished.
#[test]
fn a_terminal_is_in_one_state() {
  assert_eq!(SessionState::of(true, true, true), SessionState::NeedsYou);
  assert_eq!(SessionState::of(false, true, true), SessionState::Working);
  assert_eq!(SessionState::of(false, false, true), SessionState::Done);
  assert_eq!(SessionState::of(false, false, false), SessionState::Idle);
}

/// Only the largest unit is shown.
#[test]
fn ages_are_short() {
  let shown = [59, 300, 3 * 3600, 49 * 3600].map(|seconds| age(Duration::from_secs(seconds)));
  assert_eq!(shown, ["now", "5m", "3h", "2d"]);
}

/// The working mark is not part of the name of a conversation.
#[test]
fn titles_lose_their_work_mark() {
  assert_eq!(["✳ Fix the build", "⠂ Fix the build", "Fix the build"].map(conversation_title), ["Fix the build"; 3]);
}
