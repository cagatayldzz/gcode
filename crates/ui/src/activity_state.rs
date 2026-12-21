//! What a terminal of the activity list is doing, and how long ago that began.

use std::time::Duration;

/// What a conversation is doing right now, which its card marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SessionState {
  NeedsYou,
  Done,
  Working,
  Idle,
}

impl SessionState {
  /// Asking for the user comes first, then running work, then work that ended unseen.
  pub fn of(attention: bool, working: bool, done: bool) -> Self {
    match (attention, working, done) {
      (true, _, _) => Self::NeedsYou,
      (false, true, _) => Self::Working,
      (false, false, true) => Self::Done,
      (false, false, false) => Self::Idle,
    }
  }
}

/// A short age: "now", "5m", "3h", "2d".
pub(crate) fn age(elapsed: Duration) -> String {
  let minutes = elapsed.as_secs() / 60;
  match minutes {
    0 => "now".to_string(),
    1..60 => format!("{minutes}m"),
    60..1440 => format!("{}h", minutes / 60),
    _ => format!("{}d", minutes / 1440),
  }
}

/// A conversation's title without the mark in front of it that shows whether the assistant works.
pub(crate) fn conversation_title(title: &str) -> &str {
  title.trim_start_matches(|mark: char| mark == '✳' || ('\u{2800}'..='\u{28ff}').contains(&mark) || mark.is_whitespace())
}
