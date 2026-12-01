//! Checks project configuration parsing, partial failure reporting, and command validation.

use std::{fs, path::PathBuf};
use ws_storage::{LineEndings, ProjectConfig, ProjectEditorSettings};

fn project(name: &str) -> PathBuf {
  let dir = std::env::temp_dir().join(format!("ws-project-config-{name}-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(dir.join(ws_storage::config_folder())).unwrap();
  dir
}

#[test]
fn a_project_without_the_folder_has_the_defaults() {
  let dir = std::env::temp_dir().join(format!("ws-project-config-none-{}", std::process::id()));
  fs::create_dir_all(&dir).unwrap();
  assert_eq!(ProjectConfig::load(&dir), ProjectConfig::default());
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn settings_override_only_what_they_name() {
  let dir = project("settings");
  fs::write(dir.join(ws_storage::config_folder()).join("settings.json"), r#"{"tab_size": 4, "format_on_save": true, "line_endings": "lf"}"#).unwrap();
  let config = ProjectConfig::load(&dir);
  assert!(config.problems.is_empty(), "{:?}", config.problems);
  let stored = ProjectEditorSettings { tab_size: 2, hard_tabs: true, line_endings: LineEndings::Preserve, format_on_save: false };
  let effective = config.editor.apply(stored);
  assert_eq!((effective.tab_size, effective.hard_tabs, effective.line_endings, effective.format_on_save), (4, true, LineEndings::Lf, true));
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_bad_value_is_reported_and_the_rest_of_the_file_still_counts() {
  let dir = project("bad-values");
  fs::write(dir.join(ws_storage::config_folder()).join("settings.json"), r#"{"tab_size": 99, "hard_tabs": "yes", "format_on_save": true}"#).unwrap();
  let config = ProjectConfig::load(&dir);
  assert_eq!(config.problems.len(), 2, "{:?}", config.problems);
  assert_eq!(config.editor.format_on_save, Some(true));
  assert_eq!(config.editor.tab_size, None);
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn damaged_json_names_its_file_and_does_not_stop_the_others() {
  let dir = project("damaged");
  fs::write(dir.join(ws_storage::config_folder()).join("settings.json"), "{ not json").unwrap();
  fs::write(dir.join(ws_storage::config_folder()).join("extensions.json"), r#"{"recommendations": ["issues", "issues", "Bad Id"]}"#).unwrap();
  let config = ProjectConfig::load(&dir);
  assert!(config.problems.iter().any(|problem| problem.starts_with("settings.json")));
  assert!(config.problems.iter().any(|problem| problem.starts_with("extensions.json")));
  assert_eq!(config.recommended_extensions, vec!["issues".to_string()]);
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn tasks_need_a_name_and_a_one_line_command_and_names_are_unique() {
  let dir = project("tasks");
  fs::write(
    dir.join(ws_storage::config_folder()).join("tasks.json"),
    r#"{"tasks": [
      {"name": "test", "command": "cargo test --workspace"},
      {"name": "test", "command": "cargo test again"},
      {"name": "-rf", "command": "ls"},
      {"name": "multi", "command": "one\ntwo"},
      {"name": "", "command": "ls"},
      {"name": "dev", "command": "bun run dev"}
    ]}"#,
  )
  .unwrap();
  let config = ProjectConfig::load(&dir);
  let names: Vec<&str> = config.tasks.iter().map(|task| task.name.as_str()).collect();
  assert_eq!(names, ["test", "dev"]);
  assert_eq!(config.tasks[0].command, "cargo test --workspace", "the first of two equal names counts");
  assert_eq!(config.problems.len(), 4, "{:?}", config.problems);
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn agent_instructions_are_the_trimmed_text_and_too_long_ones_are_refused() {
  let dir = project("agents");
  fs::write(dir.join(ws_storage::config_folder()).join("agents.md"), "\n  Run the tests before you finish.\n\n").unwrap();
  assert_eq!(ProjectConfig::load(&dir).agent_instructions.as_deref(), Some("Run the tests before you finish."));
  fs::write(dir.join(ws_storage::config_folder()).join("agents.md"), "x".repeat(40 * 1024)).unwrap();
  let config = ProjectConfig::load(&dir);
  assert!(config.agent_instructions.is_none());
  assert!(config.problems.iter().any(|problem| problem.starts_with("agents.md")));
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_folder_or_a_huge_file_in_place_of_a_file_is_reported() {
  let dir = project("not-files");
  fs::create_dir_all(dir.join(ws_storage::config_folder()).join("tasks.json")).unwrap();
  fs::write(dir.join(ws_storage::config_folder()).join("settings.json"), " ".repeat(300 * 1024)).unwrap();
  let config = ProjectConfig::load(&dir);
  assert_eq!(config.problems.len(), 2, "{:?}", config.problems);
  fs::remove_dir_all(dir).unwrap();
}
