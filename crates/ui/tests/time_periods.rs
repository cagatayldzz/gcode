//! Which stretch of time the History, compare and Inbox lists put a row under.

use ws_ui::time_periods::{row_heading, time_period, TimePeriod};

/// The seconds of one day.
const DAY: i64 = 24 * 60 * 60;

/// The time the ages are measured from: noon, so that an hour either way stays on the same day.
const NOW: i64 = 1000 * DAY + DAY / 2;

/// The period of a commit made `age` seconds before now, with the days told in UTC.
fn period(age: i64) -> TimePeriod {
  time_period(Some(NOW - age), jiff::Timestamp::from_second(NOW).unwrap(), &jiff::tz::TimeZone::UTC)
}

#[test]
fn days_are_told_by_the_calendar() {
  assert_eq!(period(60 * 60), TimePeriod::Today);
  assert_eq!(period(-DAY), TimePeriod::Today);
  assert_eq!(period(13 * 60 * 60), TimePeriod::Yesterday);
  assert_eq!(period(2 * DAY), TimePeriod::LastWeek);
}

#[test]
fn longer_stretches_are_told_by_age() {
  assert_eq!(period(7 * DAY), TimePeriod::LastMonth);
  assert_eq!(period(30 * DAY), TimePeriod::LastThreeMonths);
  assert_eq!(period(90 * DAY), TimePeriod::Older);
}

#[test]
fn a_commit_without_a_time_is_old() {
  let now = jiff::Timestamp::from_second(NOW).unwrap();
  assert_eq!(time_period(None, now, &jiff::tz::TimeZone::UTC), TimePeriod::Older);
}

#[test]
fn the_newest_rows_are_the_recent_ones() {
  let now = jiff::Timestamp::from_second(NOW).unwrap();
  let heading = |place| row_heading(place, Some(NOW), now, &jiff::tz::TimeZone::UTC);
  assert_eq!(heading(4), "Recent");
  assert_eq!(heading(5), "Today");
}
