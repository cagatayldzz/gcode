//! Checks which finished commands are announced and how their duration reads.

use std::time::Duration;
use ws_ui::job_report::{duration_text, finished_message, ANNOUNCE_AFTER};

#[test]
fn durations_read_in_the_largest_fitting_unit() {
  let text = |seconds| duration_text(Duration::from_secs(seconds));
  assert_eq!((text(0).as_str(), text(59).as_str(), text(60).as_str(), text(185).as_str()), ("0s", "59s", "1m 00s", "3m 05s"));
  assert_eq!((text(3600).as_str(), text(3720).as_str()), ("1h 00m", "1h 02m"));
}

#[test]
fn only_long_commands_are_announced() {
  assert_eq!(finished_message("app", ANNOUNCE_AFTER - Duration::from_millis(1)), None);
  assert_eq!(finished_message("app", Duration::from_secs(80)).as_deref(), Some("A command in app finished after 1m 20s."));
}
