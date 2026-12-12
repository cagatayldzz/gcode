//! Parses service timestamps and formats their age for extension views.

use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds since the Unix epoch for a service's timestamp (`2026-12-01T09:30:00Z`, with or without fractions); `None` if it is not one.
pub fn parse_timestamp(text: &str) -> Option<u64> {
  let number = |range: std::ops::Range<usize>| text.get(range).and_then(|part| part.parse::<i64>().ok());
  let (year, month, day, hour, minute, second) = (number(0..4)?, number(5..7)?, number(8..10)?, number(11..13)?, number(14..16)?, number(17..19)?);
  // Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm).
  let year = if month <= 2 { year - 1 } else { year };
  let era = year.div_euclid(400);
  let year_of_era = year - era * 400;
  let day_of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
  let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
  let days = era * 146_097 + day_of_era - 719_468;
  u64::try_from(days * 86_400 + hour * 3_600 + minute * 60 + second).ok()
}

/// The seconds since the Unix epoch now.
pub fn now() -> u64 {
  SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
}

/// How long ago a timestamp was, for a label: "just now", "5m ago", "3h ago", "2d ago"; empty when it is not a timestamp.
pub fn ago(timestamp: &str) -> String {
  parse_timestamp(timestamp).map(ago_at).unwrap_or_default()
}

/// How long ago a time was, given as seconds since the Unix epoch, as `ago` words it.
pub fn ago_at(then: u64) -> String {
  match now().saturating_sub(then) {
    0..=59 => "just now".into(),
    seconds @ 60..=3599 => format!("{}m ago", seconds / 60),
    seconds @ 3600..=86399 => format!("{}h ago", seconds / 3600),
    seconds => format!("{}d ago", seconds / 86400),
  }
}
