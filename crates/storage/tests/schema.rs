//! Checks schema versions, migrations, their backups, and the fields of newer versions.

use serde_json::{json, Value};
use std::fs;
use ws_storage::{read_document, write_document, ProjectList, COMMIT, PREFERENCES, PROJECTS, SCHEMAS, VERSION_KEY};

#[test]
fn old_project_lists_are_migrated_and_the_original_is_kept() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("projects.json");
  let original = r#"{ "projects": ["/work/a"], "active": "/work/a" }"#;
  fs::write(&file, original).unwrap();

  let document = read_document(&file, &PROJECTS).unwrap();
  assert_eq!(document["projects"][0]["path"], "/work/a");
  assert_eq!(document[VERSION_KEY], PROJECTS.version());
  // Reading does not rewrite the file, and a second read neither changes the result nor the backup.
  assert_eq!(fs::read_to_string(&file).unwrap(), original);
  assert_eq!(read_document(&file, &PROJECTS).unwrap(), document);
  assert_eq!(fs::read_to_string(dir.path().join("projects.json.v0.bak")).unwrap(), original);

  let list = ProjectList::load(&file);
  assert_eq!(list.projects.len(), 1);
  list.save(&file).unwrap();
  let saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
  assert_eq!(saved[VERSION_KEY], 1);
  assert_eq!(fs::read_to_string(dir.path().join("projects.json.v0.bak")).unwrap(), original);
}

#[test]
fn a_change_of_version_alone_needs_no_backup() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("preferences.json");
  fs::write(&file, r#"{ "theme": "dark" }"#).unwrap();
  assert_eq!(read_document(&file, &PREFERENCES).unwrap()["theme"], "dark");
  assert!(!dir.path().join("preferences.json.v0.bak").exists());
}

#[test]
fn unknown_fields_and_newer_versions_survive_a_save() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("preferences.json");
  fs::write(&file, r#"{ "schema_version": 7, "theme": "dark", "from_the_future": [1] }"#).unwrap();
  write_document(&file, &PREFERENCES, json!({ "theme": "light" })).unwrap();
  let saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
  assert_eq!(saved, json!({ "schema_version": 7, "theme": "light", "from_the_future": [1] }));
}

#[test]
fn retired_fields_are_not_carried_over() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("commit.json");
  fs::write(&file, r#"{ "api_key": "plain", "model": "m" }"#).unwrap();
  write_document(&file, &COMMIT, json!({ "model": "n" })).unwrap();
  let saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
  assert!(saved.get("api_key").is_none());
}

/// Reopening after quarantine still migrates the saved backup and preserves its original bytes.
#[test]
fn damaged_data_falls_back_to_the_backup_and_an_interrupted_migration_restarts() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("projects.json");
  // A backup from before the damage is read and migrated like the file itself.
  let original = r#"{ "projects": ["/work/a"], "extra": true }"#;
  fs::write(dir.path().join("projects.json.bak"), original).unwrap();
  fs::write(&file, "{ torn").unwrap();
  assert_eq!(read_document(&file, &PROJECTS).unwrap()["projects"][0]["path"], "/work/a");
  assert!(dir.path().join("projects.json.corrupt").exists());
  assert!(!file.exists());
  assert_eq!(read_document(&file, &PROJECTS).unwrap()["projects"][0]["path"], "/work/a");
  assert_eq!(fs::read_to_string(dir.path().join("projects.json.v0.bak")).unwrap(), original);
  let projects = ProjectList::load(&file);
  projects.save(&file).unwrap();
  assert_eq!(read_document(&file, &PROJECTS).unwrap()["extra"], true);
}

#[test]
fn every_document_has_its_own_name_and_a_version() {
  let mut names: Vec<_> = SCHEMAS.iter().map(|schema| schema.name).collect();
  names.sort_unstable();
  names.dedup();
  assert_eq!(names.len(), SCHEMAS.len());
  assert!(SCHEMAS.iter().all(|schema| schema.version() >= 1));
}
