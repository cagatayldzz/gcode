//! The stretches of time the History, compare and Inbox lists part their rows into.

use crate::strings::tr;

/// One stretch of time, the newest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimePeriod {
  Today,
  Yesterday,
  LastWeek,
  LastMonth,
  LastThreeMonths,
  Older,
}

// What a period is called on screen.
impl TimePeriod {
  /// The heading shown above the rows of the period.
  pub fn title(self) -> &'static str {
    match self {
      Self::Today => tr("navigatorSessionsToday"),
      Self::Yesterday => tr("navYesterday"),
      Self::LastWeek => tr("navLast7Days"),
      Self::LastMonth => tr("timePeriodsLastMonth"),
      Self::LastThreeMonths => tr("timePeriodsLastThreeMonths"),
      Self::Older => tr("commonOlder"),
    }
  }
}

/// The period of a commit made at `time` (seconds since the epoch), by the calendar days of `zone` as
/// seen at `now`.
pub fn time_period(time: Option<i64>, now: jiff::Timestamp, zone: &jiff::tz::TimeZone) -> TimePeriod {
  const DAY: i64 = 24 * 60 * 60;
  // A commit with no known time, or one beyond what a moment can hold, is simply old.
  let Some(then) = time.and_then(|second| jiff::Timestamp::from_second(second).ok()) else { return TimePeriod::Older };
  let today = zone.to_datetime(now).date();
  let day = zone.to_datetime(then).date();
  // A commit dated ahead of this clock counts as made today, so that it does not fall among the old ones.
  if day >= today {
    return TimePeriod::Today;
  }
  if today.yesterday().is_ok_and(|yesterday| day == yesterday) {
    return TimePeriod::Yesterday;
  }
  // The longer stretches are counted back from this moment, as in the thread list.
  match now.as_second() - then.as_second() {
    age if age < 7 * DAY => TimePeriod::LastWeek,
    age if age < 30 * DAY => TimePeriod::LastMonth,
    age if age < 90 * DAY => TimePeriod::LastThreeMonths,
    _ => TimePeriod::Older,
  }
}

/// How many of the newest rows stand under "Recent", as many as the branches the compare list has there.
const RECENT_ROWS: usize = 5;

/// The heading of a row in a list that has the newest first: the first few are the recent ones, the rest go by their period.
/// `place` counts the rows of the list from zero.
pub fn row_heading(place: usize, time: Option<i64>, now: jiff::Timestamp, zone: &jiff::tz::TimeZone) -> &'static str {
  if place < RECENT_ROWS {
    tr("navRecent")
  } else {
    time_period(time, now, zone).title()
  }
}
