//! The time of day a schedule keeps in its time zone, and what changing it does.

use jiff::{civil::date, tz::TimeZone};
use ws_storage::{Automation, Every, Schedule, ScheduleError};

/// The seconds since the epoch of a time on the clock of a zone.
fn at(zone: &str, year: i16, month: i8, day: i8, hour: i8, minute: i8) -> u64 {
  let zone = TimeZone::get(zone).unwrap();
  date(year, month, day).at(hour, minute, 0, 0).to_zoned_datetime(zone).unwrap().timestamp().as_second() as u64
}

/// A daily run at this time of the zone.
fn daily(hour: i8, zone: &str) -> Schedule {
  Schedule { every: Every::Day, hour, zone: zone.into(), ..Default::default() }
}

/// A saved automation with this schedule, set at `now`.
fn scheduled(now: u64, schedule: &Schedule) -> Automation {
  let mut automation = Automation { enabled: true, ..Default::default() };
  automation.set_schedule(now, schedule).unwrap();
  automation
}

/// 09:00 stays 09:00 on both sides of a change of the clocks.
#[test]
fn a_daily_run_keeps_its_time_when_the_clocks_change() {
  let mut automation = scheduled(at("Europe/London", 2027, 3, 27, 8, 0), &daily(9, "Europe/London"));
  assert_eq!(automation.next_run(), at("Europe/London", 2027, 3, 27, 9, 0));
  assert!(automation.claim(automation.next_run()));
  assert_eq!(automation.next_run(), at("Europe/London", 2027, 3, 28, 9, 0));
}

/// A time that a day skips is run later that day only.
#[test]
fn a_skipped_time_comes_back_the_day_after() {
  let mut automation = scheduled(at("Europe/London", 2027, 3, 27, 2, 0), &Schedule { minute: 30, ..daily(1, "Europe/London") });
  assert!(automation.claim(at("Europe/London", 2027, 3, 28, 3, 0)));
  assert_eq!(automation.next_run(), at("Europe/London", 2027, 3, 29, 1, 30));
}

/// The days missed while the computer was off count once.
#[test]
fn missed_days_run_once() {
  let mut automation = scheduled(at("Europe/London", 2027, 1, 1, 8, 0), &daily(9, "Europe/London"));
  let now = at("Europe/London", 2027, 1, 20, 8, 59);
  assert!(automation.claim(now));
  assert!(!automation.claim(now));
  assert_eq!(automation.next_run(), at("Europe/London", 2027, 1, 20, 9, 0));
}

/// A weekly run keeps its weekday.
#[test]
fn a_weekly_run_keeps_its_day() {
  // 2027-01-04 is a Monday.
  let weekly = Schedule { every: Every::Week, weekday: 2, ..daily(9, "UTC") };
  let mut automation = scheduled(at("UTC", 2027, 1, 4, 8, 0), &weekly);
  assert_eq!(automation.next_run(), at("UTC", 2027, 1, 6, 9, 0));
  automation.skip_missed(at("UTC", 2027, 1, 22, 0, 0));
  assert_eq!(automation.next_run(), at("UTC", 2027, 1, 27, 9, 0));
}

/// Another zone moves the next run; the same schedule written again does not.
#[test]
fn a_change_of_zone_moves_the_next_run() {
  let now = at("UTC", 2027, 1, 4, 0, 0);
  let mut automation = scheduled(now, &daily(9, "UTC"));
  automation.set_schedule(now + 60, &daily(9, "Asia/Tokyo")).unwrap();
  assert_eq!(automation.next_run(), at("Asia/Tokyo", 2027, 1, 5, 9, 0));
  let before = automation.clone();
  automation.set_schedule(now + 7_200, &daily(9, "Asia/Tokyo")).unwrap();
  assert_eq!(automation, before);
}

/// What cannot be scheduled is refused and changes nothing.
#[test]
fn refuses_an_unknown_zone_or_time() {
  let mut automation = scheduled(at("UTC", 2027, 1, 4, 0, 0), &daily(9, "UTC"));
  let before = automation.clone();
  assert_eq!(automation.set_schedule(0, &daily(9, "Mars/Olympus")), Err(ScheduleError::Zone));
  assert_eq!(automation.set_schedule(0, &daily(24, "UTC")), Err(ScheduleError::Time));
  assert_eq!(automation, before);
}

/// Resuming does not make up for the pause, and a finished single run is not resumed.
#[test]
fn resuming_skips_what_was_paused() {
  let mut automation = scheduled(at("UTC", 2027, 1, 4, 0, 0), &daily(9, "UTC"));
  automation.switch(false, at("UTC", 2027, 1, 4, 1, 0));
  automation.switch(true, at("UTC", 2027, 1, 9, 12, 0));
  assert_eq!(automation.next_run(), at("UTC", 2027, 1, 10, 9, 0));
  let mut once = scheduled(at("UTC", 2027, 1, 4, 0, 0), &Schedule { once: true, ..daily(9, "UTC") });
  assert!(once.claim(at("UTC", 2027, 1, 4, 9, 0)));
  once.switch(true, at("UTC", 2027, 1, 5, 0, 0));
  assert!(once.completed && !once.enabled);
}

/// A run notes when it ended.
#[test]
fn a_run_notes_its_end() {
  let mut automation = Automation::default();
  automation.begin_run(10, "thread");
  assert!(automation.finish_run(25, "thread", None));
  assert_eq!((automation.runs[0].started, automation.runs[0].ended), (10, 25));
}

/// A schedule of minutes counts from when it was set, needs no time of day and skips the periods that were missed.
#[test]
fn minute_schedules_count_from_when_they_were_set() {
  let mut automation = Automation { enabled: true, ..Default::default() };
  let every_five = Schedule { every: Every::FiveMinutes, hour: -1, ..daily(9, "UTC") };
  automation.set_schedule(1_000, &every_five).unwrap();
  assert_eq!(automation.next_run(), 1_300);
  assert!(!automation.claim(1_299));
  assert!(automation.claim(1_300 + 700));
  assert_eq!(automation.next_run(), 2_200);
}
