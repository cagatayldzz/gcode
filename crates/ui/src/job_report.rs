//! The words for a terminal command that finished while the user was elsewhere.

use crate::strings::trf;
use std::time::Duration;

/// Commands shorter than this finish before anyone looks away, so they are not announced.
pub const ANNOUNCE_AFTER: Duration = Duration::from_secs(10);

/// "45s", "3m 05s", "1h 02m".
pub fn duration_text(elapsed: Duration) -> String {
  let seconds = elapsed.as_secs();
  match seconds {
    0..=59 => format!("{seconds}s"),
    60..=3599 => format!("{}m {:02}s", seconds / 60, seconds % 60),
    _ => format!("{}h {:02}m", seconds / 3600, seconds % 3600 / 60),
  }
}

/// The notification for a command that ran for `elapsed` in `place`, or `None` when it was too short to announce.
pub fn finished_message(place: &str, elapsed: Duration) -> Option<String> {
  (elapsed >= ANNOUNCE_AFTER).then(|| trf("A command in {place} finished after {}.", &[&place, &duration_text(elapsed)]))
}
