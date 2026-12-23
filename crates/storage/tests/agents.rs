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
