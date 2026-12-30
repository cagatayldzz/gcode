//! When an automation starts, and which added account is used.

use ws_storage::{AgentAccount, AgentPreferences, Automation, Every, MissingAccount, RunOutcome, OWN_SIGN_IN};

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

/// An automation that repeats every hour, first due at 4600.
fn hourly() -> Automation {
  Automation { every: Every::Hour, enabled: true, last_run: 1_000, ..Default::default() }
}

/// A due time is taken once, and a run that is still going holds the next one back.
#[test]
fn a_due_time_is_run_once_and_runs_do_not_overlap() {
  let mut automation = hourly();
  assert!(automation.claim(4_600));
  assert!(!automation.claim(4_600));
  automation.begin_run(4_600, "a");
  // The next time finds it going and is skipped, so its end starts nothing before the time after.
  assert!(!automation.claim(4_600 + 3_600));
  assert_eq!(automation.next_run(), 4_600 + 2 * 3_600);
  assert!(automation.finish_run(9_000, "a", None));
  assert_eq!(automation.runs[0].outcome, RunOutcome::Succeeded);
  assert!(!automation.claim(9_000));
  assert!(automation.claim(4_600 + 2 * 3_600));
}

/// A failed run is tried again twice, later each time, and then given up until the next due time.
#[test]
fn a_failed_run_is_tried_a_bounded_number_of_times() {
  let mut automation = Automation { once: true, ..hourly() };
  assert!(automation.claim(4_600));
  let mut now = 4_600;
  for attempt in 1..=3 {
    automation.begin_run(now, "a");
    assert_eq!(automation.runs.last().unwrap().attempt, attempt);
    assert!(automation.finish_run(now, "a", Some("offline".into())));
    if attempt < 3 {
      assert!(!automation.claim(now + 300 * u64::from(attempt) - 1));
      now += 300 * u64::from(attempt);
      assert!(automation.claim(now));
    }
  }
  assert!(!automation.claim(u64::MAX));
}

/// What was still going when the app started is ended, and only a few runs are remembered.
#[test]
fn runs_left_over_are_ended_and_the_history_is_bounded() {
  let mut automation = hourly();
  for at in 0..20 {
    automation.begin_run(at, "a");
  }
  assert_eq!(automation.runs.len(), 10);
  assert!(automation.interrupt_runs(20));
  assert!(!automation.running(100));
}

#[test]
fn an_automation_runs_on_its_chosen_account_and_never_on_another_for_a_removed_one() {
  let account = |id: &str| AgentAccount { id: id.into(), agent: "claude".into(), ..Default::default() };
  let mut agents = AgentPreferences { accounts: vec![account("work"), account("home")], ..Default::default() };
  agents.selected.insert("claude".into(), "work".into());
  let chosen = |account: &str| Automation { agent: "claude".into(), account: account.into(), ..Default::default() };
  let used = |account: &str| agents.automation_account(&chosen(account)).map(|found| found.map(|account| account.id.as_str()));
  assert_eq!(used(""), Ok(Some("work")));
  assert_eq!(used("home"), Ok(Some("home")));
  assert_eq!(used(OWN_SIGN_IN), Ok(None));
  assert_eq!(used("removed"), Err(MissingAccount));
}
