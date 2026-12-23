//! The backup commands: the same engine as the app, a password that never travels as an argument, and exit codes and JSON that scripts can
//! rely on. Everything runs against scratch data and home folders; the credential store is a memory store.

use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};
use ws_cli::backup::{create, read_password, restore, verify, CreateArgs, Environment, PasswordSource, RestoreArgs};
use ws_hosting::{MemoryStore, Secrets};

/// Writes a JSON document, creating its folder.
fn put(path: &Path, value: Value) {
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(path, serde_json::to_string_pretty(&value).unwrap()).unwrap();
}

/// A data folder with settings, a project, an account, trust and two secrets in the store.
fn machine(store: &MemoryStore) -> (tempfile::TempDir, tempfile::TempDir) {
  let (data, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
  let project = home.path().join("code/app").to_string_lossy().into_owned();
  put(&data.path().join("preferences.json"), json!({ "theme": "dark" }));
  put(&data.path().join("projects.json"), json!({ "projects": [{ "path": project }], "categories": [] }));
  put(&data.path().join("accounts.json"), json!({ "accounts": [{ "provider": "github", "host": "github.com", "username": "octo" }] }));
  put(&data.path().join("trust.json"), json!({ "projects": [project], "grants": [] }));
  let mut secrets = Secrets::load(&data.path().join("secrets.json"));
  secrets.set_in(store, "TOKEN", "ci", "s3cret-value").unwrap();
  secrets.set_in(store, "OTHER", "", "second").unwrap();
  (data, home)
}

/// The machine the commands work on.
fn environment<'a>(data: &Path, home: &Path, store: &'a MemoryStore, points: &'a MemoryStore) -> Environment<'a> {
  Environment { data_dir: data.to_path_buf(), home: home.to_path_buf(), store, points, now: 1_800_000_000 }
}

/// A backup with secrets is verified, restored on an empty machine and the secrets come back; without the password they stay in the file.
#[test]
fn create_verify_and_restore_with_secrets() {
  let (store, points) = (MemoryStore::default(), MemoryStore::default());
  let (data, home) = machine(&store);
  let output = tempfile::tempdir().unwrap().keep().join("backup.json");
  let args = CreateArgs { output: Some(output.clone()), include_secrets: true, ..CreateArgs::default() };
  let created = create(&environment(data.path(), home.path(), &store, &points), &args, Some("correct horse")).unwrap();
  assert_eq!(created.secrets, Some(2));
  assert!(created.sections.iter().any(|name| name == "projects/default"));
  let text = fs::read_to_string(&output).unwrap();
  assert!(!text.contains("s3cret-value") && !text.contains(home.path().to_str().unwrap()));
  // Verifying needs no password, and checks the secrets when there is one.
  let plain = verify(&output, None).unwrap();
  assert!(plain.problems.is_empty() && plain.secrets == "not checked");
  let opened = verify(&output, Some("correct horse")).unwrap();
  assert_eq!((opened.secrets, opened.secrets_count, opened.problems.len()), ("ok", 2, 0));
  let refused = verify(&output, Some("wrong horse!")).unwrap();
  assert_eq!(refused.secrets, "refused");
  assert!(!refused.problems.is_empty());
  // A restore on another machine.
  let (target, other_home, empty) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), MemoryStore::default());
  let env = environment(target.path(), other_home.path(), &empty, &points);
  let without = restore(&env, &output, &RestoreArgs::default(), None).unwrap();
  assert_eq!((without.secrets, without.secrets_added), ("needs a password", 0));
  assert!(!target.path().join("secrets.json").exists());
  let checked = restore(&env, &output, &RestoreArgs { dry_run: true, ..RestoreArgs::default() }, Some("correct horse")).unwrap();
  assert_eq!(checked.secrets, "checked");
  assert!(!target.path().join("secrets.json").exists());
  let done = restore(&env, &output, &RestoreArgs::default(), Some("correct horse")).unwrap();
  assert_eq!((done.secrets, done.secrets_added), ("restored", 2));
  let restored = Secrets::load(&target.path().join("secrets.json"));
  assert_eq!(restored.values_in(&empty, target.path()).iter().find(|entry| entry.name == "TOKEN").unwrap().value, "s3cret-value");
  // Trust is only listed, and the project path follows the new home folder.
  assert!(done.report.trust.is_some() && !target.path().join("trust.json").exists());
  let projects: Value = serde_json::from_str(&fs::read_to_string(target.path().join("projects.json")).unwrap()).unwrap();
  assert_eq!(projects["projects"][0]["path"], other_home.path().join("code").join("app").to_str().unwrap());
}

/// An existing file is kept without `--force`, secrets need a password, and a backup without them says so.
#[test]
fn create_refuses_to_overwrite_and_to_seal_without_a_password() {
  let (store, points) = (MemoryStore::default(), MemoryStore::default());
  let (data, home) = machine(&store);
  let env = environment(data.path(), home.path(), &store, &points);
  let output = tempfile::tempdir().unwrap().keep().join("backup.json");
  let args = CreateArgs { output: Some(output.clone()), ..CreateArgs::default() };
  let made = create(&env, &args, None).unwrap();
  assert_eq!(made.secrets, None);
  assert!(made.notes.iter().any(|note| note.contains("not included")));
  assert!(create(&env, &args, None).unwrap_err().contains("--force"));
  assert!(create(&env, &CreateArgs { force: true, ..args.clone() }, None).is_ok());
  let sealed = CreateArgs { include_secrets: true, force: true, ..args };
  assert!(create(&env, &sealed, None).unwrap_err().contains("password"));
  assert!(create(&env, &sealed, Some("short")).is_err());
  // No file of a failed attempt is left behind.
  assert!(fs::read_to_string(&output).unwrap().contains("not included"));
}

/// The password comes from a file, only its first line counts, and an empty one is refused.
#[test]
fn the_password_is_read_from_a_file() {
  let directory = tempfile::tempdir().unwrap();
  let file = directory.path().join("pw");
  fs::write(&file, "correct horse\nsecond line\n").unwrap();
  assert_eq!(read_password(&PasswordSource::File(file.clone()), true).unwrap(), "correct horse");
  fs::write(&file, "\n").unwrap();
  assert!(read_password(&PasswordSource::File(file), false).is_err());
  assert!(read_password(&PasswordSource::File(directory.path().join("missing")), false).is_err());
}

/// Runs the tool on scratch folders and returns the status, the standard output and the standard error.
fn run(data: &Path, home: &Path, args: &[&str]) -> (i32, String, String) {
  let output = Command::new(env!("CARGO_BIN_EXE_ws-cli"))
    .args(args)
    .env(ws_product::env_name("DATA_DIR"), data)
    .env("HOME", home)
    .stdin(std::process::Stdio::null())
    .output()
    .unwrap();
  (output.status.code().unwrap(), String::from_utf8_lossy(&output.stdout).into_owned(), String::from_utf8_lossy(&output.stderr).into_owned())
}

/// The program creates, verifies and restores with `--json`, uses exit codes, and never writes the home folder into what it prints.
#[test]
fn the_program_has_exit_codes_and_json_output() {
  let store = MemoryStore::default();
  let (data, home) = machine(&store);
  let output = tempfile::tempdir().unwrap().keep().join("b.json");
  let path = output.to_str().unwrap();
  let (status, out, _) = run(data.path(), home.path(), &["backup", "create", "--output", path, "--json"]);
  assert_eq!(status, 0, "{out}");
  let created: Value = serde_json::from_str(&out).unwrap();
  assert!(created["sections"].as_array().unwrap().len() >= 4 && created["secrets"].is_null());
  // Secrets need a password: with no terminal and no file the command says so and exits with an error.
  let never = tempfile::tempdir().unwrap().keep().join("never-written.json");
  let (status, _, err) = run(data.path(), home.path(), &["backup", "create", "--output", never.to_str().unwrap(), "--include-secrets"]);
  assert_eq!(status, 1);
  assert!(err.contains("password") && !never.exists());
  let (status, out, _) = run(data.path(), home.path(), &["backup", "verify", path, "--json"]);
  assert_eq!(status, 0);
  assert_eq!(serde_json::from_str::<Value>(&out).unwrap()["ok"], true);
  // A restore on another machine, first as a dry run.
  let (target, other_home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
  let (status, out, _) = run(target.path(), other_home.path(), &["backup", "restore", path, "--dry-run", "--json"]);
  assert_eq!(status, 0, "{out}");
  assert_eq!(serde_json::from_str::<Value>(&out).unwrap()["dry_run"], true);
  assert_eq!(fs::read_dir(target.path()).unwrap().count(), 0);
  let (status, out, _) = run(target.path(), other_home.path(), &["backup", "restore", path, "--section", "projects"]);
  assert_eq!(status, 0, "{out}");
  assert!(out.contains("Restored: projects/default") && out.contains("Project folder not found"));
  assert!(target.path().join("projects.json").exists() && !target.path().join("preferences.json").exists());
  // The missing folder is printed with the separator of this system.
  assert!(out.contains(other_home.path().join("code").join("app").to_str().unwrap()), "{out}");
  // A damaged archive exits with 1 and writes nothing; an unknown command exits with 2.
  let text = fs::read_to_string(&output).unwrap().replace("\"theme\\\": \\\"dark\\\"", "\"theme\\\": \\\"evil\\\"");
  fs::write(&output, text).unwrap();
  let (status, out, _) = run(data.path(), home.path(), &["backup", "verify", path]);
  assert_eq!(status, 1, "{out}");
  assert!(out.contains("damaged"));
  let fresh = tempfile::tempdir().unwrap();
  assert_eq!(run(fresh.path(), home.path(), &["backup", "restore", path]).0, 1);
  assert_eq!(fs::read_dir(fresh.path()).unwrap().count(), 0);
  assert_eq!(run(data.path(), home.path(), &["backup", "frobnicate"]).0, 2);
  assert_eq!(run(data.path(), home.path(), &["backup"]).0, 2);
}

/// The program restores with a merge and a remap, lists its restore points as JSON, undoes the restore, and the preview of a dry run is the
/// report of the real run.
#[test]
fn the_program_merges_remaps_lists_restore_points_and_undoes() {
  let store = MemoryStore::default();
  let (data, home) = machine(&store);
  let output = tempfile::tempdir().unwrap().keep().join("b.json");
  let path = output.to_str().unwrap();
  assert_eq!(run(data.path(), home.path(), &["backup", "create", "--output", path]).0, 0);
  let (target, other_home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
  put(&target.path().join("projects.json"), json!({ "projects": [{ "path": "/opt/mine" }], "categories": [] }));
  let arguments = ["backup", "restore", path, "--section", "projects", "--merge", "projects", "--remap", "~/code=/srv/work", "--json"];
  let mut dry = arguments.to_vec();
  dry.push("--dry-run");
  let (status, preview, _) = run(target.path(), other_home.path(), &dry);
  assert_eq!(status, 0, "{preview}");
  assert_eq!(fs::read_dir(target.path()).unwrap().count(), 1);
  let (status, real, _) = run(target.path(), other_home.path(), &arguments);
  assert_eq!(status, 0, "{real}");
  let (preview, real): (Value, Value) = (serde_json::from_str(&preview).unwrap(), serde_json::from_str(&real).unwrap());
  for key in ["restored", "sections", "conflicts", "missing_projects", "sign_in"] {
    assert_eq!(preview[key], real[key], "{key} differs between the preview and the run");
  }
  assert!(real["restore_point"].is_string() && preview["restore_point"].is_null());
  let projects: Value = serde_json::from_str(&fs::read_to_string(target.path().join("projects.json")).unwrap()).unwrap();
  let paths: Vec<&str> = projects["projects"].as_array().unwrap().iter().map(|project| project["path"].as_str().unwrap()).collect();
  assert_eq!(paths, vec!["/opt/mine", "/srv/work/app"]);
  let (_, listed, _) = run(target.path(), other_home.path(), &["backup", "restore-points", "--json"]);
  let listed: Value = serde_json::from_str(&listed).unwrap();
  assert_eq!((listed[0]["state"].clone(), listed[0]["id"].clone()), (json!("done"), real["restore_point"].clone()));
  let (status, _, _) = run(target.path(), other_home.path(), &["backup", "undo"]);
  assert_eq!(status, 0);
  let projects: Value = serde_json::from_str(&fs::read_to_string(target.path().join("projects.json")).unwrap()).unwrap();
  assert_eq!(projects["projects"].as_array().unwrap().len(), 1);
  assert_eq!(run(target.path(), other_home.path(), &["backup", "undo"]).0, 1);
  // A conflict choice that does not exist is a usage error of the command.
  assert_eq!(run(target.path(), other_home.path(), &["backup", "restore", path, "--on-conflict", "maybe"]).0, 1);
}
