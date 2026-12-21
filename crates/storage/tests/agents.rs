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
