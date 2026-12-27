//! What the phone is shown of the scheduled tasks, held against `fixtures/automations.json`, which the mobile app's tests read too,
//! and how the schedule it writes is read.

use serde_json::{json, Value};
use ws_remote::{AutomationDraft, Method};
use ws_storage::{Automation, Every, Schedule};

/// The answer both apps are tested against.
const ANSWER: &str = include_str!("fixtures/automations.json");

/// 2027-01-04 09:00 UTC, a Monday.
const MONDAY: u64 = 1_799_053_200;

/// A daily automation that failed once and is being tried again.
fn automation() -> Automation {
  let mut automation = Automation {
    id: "1".into(),
    name: "Nightly".into(),
    prompt: "Check the build".into(),
    project: "/sample".into(),
    agent: "assistant".into(),
    enabled: true,
    ..Default::default()
  };
  let schedule = Schedule { every: Every::Day, hour: 9, zone: "UTC".into(), ..Default::default() };
  automation.set_schedule(MONDAY, &schedule).unwrap();
  automation.begin_run(MONDAY, "thread-1");
  automation.finish_run(MONDAY + 30, "thread-1", Some("No network".into()));
  automation.begin_run(MONDAY + 60, "gone");
  automation
}

/// The list is encoded as the mobile app is tested to read it; a conversation that cannot be shown is not named.
#[test]
fn encodes_what_the_phone_reads() {
  let mut line = ws_remote::automation(&automation(), "Sample", "Assistant", MONDAY + 90, |id| id == "thread-1");
  assert_eq!(line["state"], "running");
  // Shown in the fixture as it is between runs.
  line["state"] = "scheduled".into();
  let answer = ws_remote::automations(
    true,
    "Europe/London",
    [("/sample".to_string(), "Sample".to_string())],
    [("assistant".to_string(), "Assistant".to_string())],
    vec![json!({ "name": "Check dependencies", "every": "week", "prompt": "Check them." })],
    vec![line],
  );
  assert_eq!(answer, serde_json::from_str::<Value>(ANSWER).unwrap(), "{answer}");
}

/// A time is needed for everything but an hourly schedule.
#[test]
fn reads_the_written_schedule() {
  let draft = |every, time: &str| AutomationDraft {
    name: "Nightly".into(),
    prompt: "Check".into(),
    project: "/sample".into(),
    agent: "assistant".into(),
    once: false,
    every,
    time: time.into(),
    weekday: 3,
    zone: "UTC".into(),
  };
  let written = draft(Every::Week, "07:30").schedule().unwrap();
  assert_eq!((written.hour, written.minute, written.weekday, written.zone.as_str()), (7, 30, 3, "UTC"));
  assert!(draft(Every::Day, "soon").schedule().is_none());
  assert!(draft(Every::Hour, "").schedule().is_some());
  // A new one names no automation.
  let line = json!({ "method": "save_automation", "draft": {
    "name": "a", "prompt": "b", "project": "c", "agent": "d", "once": true, "every": "day", "time": "09:00", "weekday": 0, "zone": "" } });
  assert!(matches!(serde_json::from_value(line), Ok(Method::SaveAutomation { automation: None, .. })));
}
