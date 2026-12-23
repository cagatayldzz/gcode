//! When an automation starts, and which added account is used.

use ws_storage::{AgentAccount, AgentPreferences, Automation, Every};

/// An automation starts once its period has passed, and never while it is off.
#[test]
fn an_automation_is_due_after_its_period() {
  let mut automation = Automation { every: Every::Hour, enabled: true, last_run: 1_000, ..Default::default() };
  assert!(!automation.due(1_000 + 3_599));
  assert!(automation.due(1_000 + 3_600));
  automation.enabled = false;
  assert!(!automation.due(1_000_000));
}

/// A choice of account counts only for its own agent and while the account exists.
#[test]
fn the_selected_account_belongs_to_its_agent() {
  let mut agents = AgentPreferences {
    accounts: vec![AgentAccount { id: "a".into(), agent: "claude".into(), name: "Work".into() }],
    selected: [("claude".to_string(), "a".to_string()), ("codex".to_string(), "a".to_string())].into(),
    ..Default::default()
  };
  assert!(agents.selected_account("claude").is_some());
  assert!(agents.selected_account("codex").is_none());
  agents.accounts.clear();
  assert!(agents.selected_account("claude").is_none());
}

/// Profiles have the agents and their accounts in common, while each keeps its own schedule.
#[test]
fn profiles_share_everything_but_automations() {
  let account = |id: &str| AgentAccount { id: id.into(), agent: "claude".into(), name: id.into() };
  let automation = |id: &str| Automation { id: id.into(), ..Default::default() };
  let shared = AgentPreferences { accounts: vec![account("a")], plan: true, automations: vec![automation("theirs")], ..Default::default() };
  let mut mine = AgentPreferences { automations: vec![automation("mine")], ..Default::default() };
  assert!(!mine.same_shared(&shared));
  mine.adopt_shared(&shared);
  assert!(mine.same_shared(&shared));
  assert_eq!(mine.accounts, shared.accounts);
  assert!(mine.plan);
  assert_eq!(mine.automations, vec![automation("mine")]);
}

/// Accounts of another profile are taken over once, and a removed one does not come back.
#[test]
fn gathers_only_accounts_that_are_still_signed_in() {
  let account = |id: &str| AgentAccount { id: id.into(), agent: "claude".into(), name: id.into() };
  let mut shared = AgentPreferences { accounts: vec![account("a")], ..Default::default() };
  let mut other = AgentPreferences { accounts: vec![account("a"), account("b"), account("removed")], ..Default::default() };
  other.selected.insert("claude".into(), "b".into());
  shared.gather_accounts(&other, |account| account.id != "removed");
  assert_eq!(shared.accounts, vec![account("a"), account("b")]);
  assert!(shared.selected.is_empty());
}

/// Advancing skips the periods that were missed and keeps the time of day; a single run completes.
#[test]
fn advancing_keeps_the_time_of_day_and_completes_a_single_run() {
  let mut automation = Automation { every: Every::Hour, enabled: true, last_run: 1_000, ..Default::default() };
  automation.advance(1_000 + 3 * 3_600 + 50);
  assert_eq!(automation.next_run(), 1_000 + 4 * 3_600);
  automation.once = true;
  automation.advance(20_000);
  assert!(automation.completed && !automation.enabled && !automation.due(u64::MAX));
}

/// The first run is the next time the clock shows the asked time, on the asked weekday.
#[test]
fn the_first_run_is_the_next_matching_time() {
  let zone = jiff::tz::TimeZone::UTC;
  // 1970-01-01 was a Thursday.
  assert_eq!(Automation::first_run(0, 9, 30, None, &zone), Some(9 * 3_600 + 30 * 60));
  assert_eq!(Automation::first_run(10 * 3_600, 9, 0, None, &zone), Some(86_400 + 9 * 3_600));
  assert_eq!(Automation::first_run(0, 0, 0, Some(3), &zone), Some(7 * 86_400));
}

/// A single run that was paused past its time waits for the same time again instead of counting as done.
#[test]
fn skipping_a_missed_time_does_not_complete_a_single_run() {
  let mut automation = Automation { every: Every::Day, once: true, enabled: true, last_run: 100, ..Default::default() };
  automation.skip_missed(100 + 86_400 + 60);
  assert!(!automation.completed && automation.next_run() == 100 + 2 * 86_400);
}
