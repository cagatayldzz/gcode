//! Checks what terminals are given so that agents typed by hand use the account in use.

#[path = "../src/terminal_accounts.rs"]
mod terminal_accounts;

use std::path::Path;
use terminal_accounts::{chosen, environment, inherited, write};
use ws_storage::{AgentAccount, AgentPreferences};

/// Preferences with one added account of `claude` in use.
fn preferences() -> AgentPreferences {
  let mut agents = AgentPreferences::default();
  agents.accounts.push(AgentAccount { id: "7".into(), agent: "claude".into(), name: "Account 2".into() });
  agents.selected.insert("claude".into(), "7".into());
  agents
}

#[test]
fn a_new_terminal_gets_the_folder_of_the_account_in_use() {
  let chosen = chosen(&preferences(), [("claude", "CLAUDE_CONFIG_DIR"), ("codex", "CODEX_HOME")]);
  let variables = environment(Path::new("/data/accounts"), Path::new("/data/agent-accounts"), &chosen, &[]);
  assert!(variables.iter().any(|(name, value)| name == "CLAUDE_CONFIG_DIR" && value.ends_with("7")), "{variables:?}");
  assert!(variables.iter().all(|(name, _)| name != "CODEX_HOME"), "the agent's own sign-in sets nothing: {variables:?}");
  let kept = environment(Path::new("/data/accounts"), Path::new("/data/agent-accounts"), &chosen, &["CLAUDE_CONFIG_DIR".into()]);
  assert!(kept.iter().all(|(name, _)| name != "CLAUDE_CONFIG_DIR"), "a variable set by the project is left alone: {kept:?}");
}

#[test]
fn the_file_follows_the_choice() {
  let folder = tempfile::tempdir().unwrap();
  let file = folder.path().join("shell-integration/accounts");
  let mut agents = preferences();
  write(&file, &chosen(&agents, [("claude", "CLAUDE_CONFIG_DIR")])).unwrap();
  let text = std::fs::read_to_string(&file).unwrap();
  assert!(text.starts_with("CLAUDE_CONFIG_DIR=") && text.ends_with("7\n"), "{text}");
  agents.selected.clear();
  write(&file, &chosen(&agents, [("claude", "CLAUDE_CONFIG_DIR")])).unwrap();
  assert_eq!(std::fs::read_to_string(&file).unwrap(), "CLAUDE_CONFIG_DIR=\n");
}

#[test]
fn only_inherited_folders_of_added_accounts_are_forgotten() {
  let variables = [
    ("CLAUDE_CONFIG_DIR", "/data/agent-accounts/7"),
    ("CODEX_HOME", "/home/someone/.codex-work"),
    ("SHELL_INTEGRATION_ACCOUNT_ROOT", "/data/agent-accounts"),
  ];
  let forgotten = inherited(variables.map(|(name, value)| (name.into(), value.into())));
  assert_eq!(forgotten, ["CLAUDE_CONFIG_DIR"]);
}
