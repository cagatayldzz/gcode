//! Which session logs of the agents the cleanup may remove.

use std::{
  fs::{self, File},
  path::Path,
  time::{Duration, SystemTime},
};
use ws_storage::{old_session_logs, remove_session_logs};

/// A day, the unit of the ages here.
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Writes a file under `data` that was last changed `days` ago.
fn write(data: &Path, file: &str, days: u32) {
  let path = data.join(file);
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(&path, "x").unwrap();
  File::options().write(true).open(path).unwrap().set_modified(SystemTime::now() - DAY * days).unwrap();
}

#[test]
fn removing_session_logs_keeps_recent_sessions_and_other_files() {
  let data = tempfile::tempdir().unwrap();
  let data = data.path();
  let old = "agent-accounts/1/projects/p/00000000-0000-0000-0000-000000000001";
  let used = "agent-accounts/1/projects/p/00000000-0000-0000-0000-000000000002";
  write(data, &format!("{old}.jsonl"), 10);
  write(data, &format!("{old}/subagents/a.jsonl"), 10);
  write(data, &format!("{used}.jsonl"), 10);
  write(data, &format!("{used}/subagents/a.jsonl"), 0);
  write(data, "agent-accounts/1/projects/p/memory/MEMORY.md", 10);
  write(data, "agent-accounts/1/settings.json", 10);
  write(data, "agent-accounts/2/sessions/2026/01/01/rollout-a.jsonl", 10);

  remove_session_logs(data, DAY * 7).unwrap();

  assert!(old_session_logs(data, DAY * 7).is_empty());
  assert!(!data.join(format!("{old}.jsonl")).exists());
  assert!(!data.join(old).exists());
  assert!(!data.join("agent-accounts/2/sessions/2026/01/01/rollout-a.jsonl").exists());
  assert!(data.join(format!("{used}.jsonl")).exists());
  assert!(data.join("agent-accounts/1/projects/p/memory/MEMORY.md").exists());
  assert!(data.join("agent-accounts/1/settings.json").exists());
}
