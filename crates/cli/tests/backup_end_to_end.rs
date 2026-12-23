//! The whole backup path, not its parts: a full data folder with several profiles and large secrets, a restore on another machine, a damaged
//! archive, a wrong password, an interrupted restore, a newer format and an undo. Every test uses temporary folders and a memory credential
//! store, so no test touches the real Keychain or the real home folder.

use serde_json::{json, Value};
use std::{fs, path::Path};
use ws_cli::backup::{create, restore, undo, verify, CreateArgs, Environment, OnConflict, RestoreArgs};
use ws_hosting::{MemoryStore, Secrets, TokenStore};
use ws_storage::{restore_backup, restore_points, Archive, PointState, RestoreOptions};

/// Writes a JSON document, creating its folder.
fn put(path: &Path, value: Value) {
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(path, serde_json::to_string_pretty(&value).unwrap()).unwrap();
}

/// Reads a JSON document.
fn get(path: &Path) -> Value {
  serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// A machine: a data folder with the default profile and two named ones, every kind of document, and secrets in a memory store.
struct Machine {
  data: tempfile::TempDir,
  home: tempfile::TempDir,
  store: MemoryStore,
  points: MemoryStore,
  long: String,
  file: Vec<u8>,
}

/// Builds the full machine.
fn full_machine() -> Machine {
  let (data, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
  let (store, points) = (MemoryStore::default(), MemoryStore::default());
  let (d, h) = (data.path(), home.path());
  let project = |name: &str| h.join("code").join(name).to_string_lossy().into_owned();
  put(
    &d.join("profiles.json"),
    json!({ "profiles": [{ "id": "default", "name": "Default" }, { "id": "work", "name": "Work" }, { "id": "lab", "name": "Lab" }], "last": "work" }),
  );
  put(
    &d.join("preferences.json"),
    json!({ "theme": "dark", "projects_dir": h.join("code").to_string_lossy(), "favorite_commands": ["ls"], "experiments": [] }),
  );
  put(&d.join("keybindings.json"), json!({ "overrides": [{ "command": "save", "keys": "cmd-s" }] }));
  put(
    &d.join("environments.json"),
    json!({ "projects": { project("app"): { "active": "dev", "profiles": { "dev": { "MODE": "debug", "DB_PASSWORD": "hunter2hunter2" } } } } }),
  );
  put(&d.join("templates.json"), json!({ "templates": [{ "name": "t", "folder": h.join("tpl").to_string_lossy() }] }));
  put(&d.join("ssh_profiles.json"), json!({ "profiles": [{ "name": "box", "host": "box", "port": 22 }] }));
  put(&d.join("extensions.json"), json!({ "enabled": ["notes"] }));
  put(&d.join("commit.json"), json!({ "model": "m", "api_url": "https://example.test" }));
  put(&d.join("window.json"), json!({ "x": 10, "y": 20, "width": 900, "height": 700 }));
  put(&d.join("recent.json"), json!({ "files": [], "projects": [{ "profile": "default", "path": project("app") }] }));
  put(&d.join("projects.json"), json!({ "projects": [{ "path": project("app"), "name": "App" }], "categories": [], "active": project("app") }));
  put(&d.join("accounts.json"), json!({ "accounts": [{ "provider": "github", "host": "github.com", "username": "octo" }] }));
  put(&d.join("trust.json"), json!({ "projects": [project("app")], "grants": [{ "secret": "BIG", "project": project("app"), "process": "agent" }] }));
  for profile in ["work", "lab"] {
    put(&d.join(format!("profiles/{profile}/projects.json")), json!({ "projects": [{ "path": project(profile) }], "categories": [] }));
    put(&d.join(format!("profiles/{profile}/preferences.json")), json!({ "theme": profile }));
  }
  // Files that a backup must leave out.
  put(&d.join("notifications.json"), json!({ "items": ["n"] }));
  fs::create_dir_all(d.join("index")).unwrap();
  fs::write(d.join("index/x.idx"), b"cache").unwrap();
  // Secrets: short, a long text that is split into pieces, and a file at the size limit.
  let long: String = (0..2000).map(|number| format!("v{number:05}-")).collect();
  let file: Vec<u8> = (0..250 * 1024).map(|number| (number % 251) as u8).collect();
  let mut secrets = Secrets::load(&d.join("secrets.json"));
  secrets.set_in(&store, "SHORT", "", "one").unwrap();
  secrets.set_in(&store, "LONG", "ci", &long).unwrap();
  let source = d.join("big.bin");
  fs::write(&source, &file).unwrap();
  secrets.set_file_in(&store, "BIG", "files", &source).unwrap();
  fs::remove_file(&source).unwrap();
  Machine { data, home, store, points, long, file }
}

impl Machine {
  /// The commands' view of this machine.
  fn env(&self) -> Environment<'_> {
    Environment {
      data_dir: self.data.path().to_path_buf(),
      home: self.home.path().to_path_buf(),
      store: &self.store,
      points: &self.points,
      now: 1_800_000_000,
    }
  }
}

/// A new machine with nothing on it.
fn empty_machine() -> Machine {
  Machine {
    data: tempfile::tempdir().unwrap(),
    home: tempfile::tempdir().unwrap(),
    store: MemoryStore::default(),
    points: MemoryStore::default(),
    long: String::new(),
    file: Vec::new(),
  }
}

/// A backup with secrets and a recovery key, written to a scratch file.
fn backup(machine: &Machine) -> (std::path::PathBuf, String) {
  let path = tempfile::tempdir().unwrap().keep().join("b.json");
  let args = CreateArgs { output: Some(path.clone()), include_secrets: true, recovery_key: true, ..CreateArgs::default() };
  let created = create(&machine.env(), &args, Some("correct horse battery")).unwrap();
  assert_eq!(created.secrets, Some(3));
  assert!(created.warnings.iter().any(|warning| warning.contains("DB_PASSWORD")));
  (path, created.recovery_key.unwrap())
}

/// Every profile, document and secret of a full machine arrives on an empty one, byte for byte, with the new machine's home folder.
#[test]
fn a_full_machine_restores_on_an_empty_one() {
  let old = full_machine();
  let (path, key) = backup(&old);
  assert!(verify(&path, Some("correct horse battery")).unwrap().problems.is_empty());
  // The recovery key opens it as well.
  assert_eq!(verify(&path, Some(&key)).unwrap().secrets_count, 3);
  let new = empty_machine();
  let restored = restore(&new.env(), &path, &RestoreArgs { apply_trust: true, ..RestoreArgs::default() }, Some("correct horse battery")).unwrap();
  assert_eq!((restored.secrets, restored.secrets_added), ("restored", 3));
  let (d, h) = (new.data.path(), new.home.path());
  for file in [
    "preferences.json",
    "keybindings.json",
    "templates.json",
    "ssh_profiles.json",
    "extensions.json",
    "commit.json",
    "window.json",
    "recent.json",
    "projects.json",
    "accounts.json",
    "trust.json",
    "profiles/work/projects.json",
    "profiles/lab/preferences.json",
    "profiles/work/preferences.json",
  ] {
    assert!(d.join(file).is_file(), "{file} was not restored");
  }
  assert!(!d.join("notifications.json").exists() && !d.join("index").exists());
  assert_eq!(get(&d.join("projects.json"))["projects"][0]["path"], h.join("code").join("app").to_str().unwrap());
  assert_eq!(get(&d.join("profiles/lab/projects.json"))["projects"][0]["path"], h.join("code").join("lab").to_str().unwrap());
  assert_eq!(get(&d.join("profiles/lab/preferences.json"))["theme"], "lab");
  assert_eq!(get(&d.join("preferences.json"))["projects_dir"], h.join("code").to_str().unwrap());
  assert_eq!(get(&d.join("recent.json"))["projects"][0]["path"], h.join("code").join("app").to_str().unwrap());
  let profiles = fs::read_to_string(d.join("profiles.json")).unwrap();
  assert!(profiles.contains("\"work\"") && profiles.contains("\"lab\""));
  // The credential-like variable stayed behind; the plain one came.
  let environments = get(&d.join("environments.json"));
  let variables = &environments["projects"][h.join("code").join("app").to_str().unwrap()]["profiles"]["dev"];
  assert_eq!((variables["MODE"].clone(), variables.get("DB_PASSWORD").is_none()), (json!("debug"), true));
  // Secrets, byte for byte, including the large file and the long text.
  let list = Secrets::load(&d.join("secrets.json"));
  assert_eq!(list.file_bytes_in(&new.store, "BIG").unwrap(), old.file);
  let values = list.values_in(&new.store, d);
  assert_eq!(values.iter().find(|entry| entry.name == "LONG").unwrap().value, old.long);
  assert_eq!(list.items.iter().find(|item| item.name == "LONG").unwrap().category, "ci");
  // No token of any account was written.
  assert!(!fs::read_to_string(d.join("accounts.json")).unwrap().contains("token"));
}

/// A wrong password writes nothing at all, not even the settings.
#[test]
fn a_wrong_password_changes_nothing() {
  let old = full_machine();
  let (path, _) = backup(&old);
  let new = empty_machine();
  let error = restore(&new.env(), &path, &RestoreArgs::default(), Some("not the password")).unwrap_err();
  assert!(error.contains("password") && !error.contains("SHORT") && !error.contains("BIG"), "{error}");
  assert_eq!(fs::read_dir(new.data.path()).unwrap().count(), 0);
  // Without a password the settings come and the secrets stay in the backup.
  let without = restore(&new.env(), &path, &RestoreArgs::default(), None).unwrap();
  assert_eq!(without.secrets, "needs a password");
  assert!(new.data.path().join("projects.json").exists() && !new.data.path().join("secrets.json").exists());
}

/// A damaged section is found by `verify`, stops a restore, and the intact sections can still be restored.
#[test]
fn a_damaged_archive_is_found_and_can_be_salvaged() {
  let old = full_machine();
  let (path, _) = backup(&old);
  let mut value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
  value["sections"]["settings/work"] = "{\"documents\":{}}".into();
  fs::write(&path, value.to_string()).unwrap();
  let check = verify(&path, None).unwrap();
  assert_eq!(check.damaged, vec!["settings/work".to_owned()]);
  assert!(check.intact.iter().any(|name| name == "projects/work"));
  let new = empty_machine();
  assert!(restore(&new.env(), &path, &RestoreArgs::default(), None).is_err());
  assert_eq!(fs::read_dir(new.data.path()).unwrap().count(), 0);
  let salvaged = restore(&new.env(), &path, &RestoreArgs { salvage: true, ..RestoreArgs::default() }, None).unwrap();
  assert_eq!(salvaged.report.damaged, vec!["settings/work".to_owned()]);
  assert!(new.data.path().join("profiles/work/projects.json").exists() && !new.data.path().join("profiles/work/preferences.json").exists());
}

/// A restore that is interrupted leaves the machine whole at the next start, and the next restore finishes the job.
#[test]
fn an_interrupted_restore_is_recovered_by_the_next_command() {
  let old = full_machine();
  let (path, _) = backup(&old);
  let new = empty_machine();
  put(&new.data.path().join("preferences.json"), json!({ "theme": "mine" }));
  let archive = Archive::read(&path).unwrap();
  let options = RestoreOptions { interrupt_after: Some(3), now: 5, ..RestoreOptions::default() };
  assert!(restore_backup(&archive, new.data.path(), new.home.path(), &options).is_err());
  assert_eq!(restore_points(new.data.path())[0].state, PointState::Applying);
  // The next command rolls it back and then restores completely.
  let done = restore(&new.env(), &path, &RestoreArgs { apply_trust: true, ..RestoreArgs::default() }, Some("correct horse battery")).unwrap();
  assert_eq!(done.recovered.len(), 1);
  assert_eq!(get(&new.data.path().join("preferences.json"))["theme"], "dark");
  assert!(restore_points(new.data.path()).iter().all(|point| point.state != PointState::Applying));
}

/// An archive of a newer format is refused by every command, and nothing is written.
#[test]
fn a_newer_format_is_refused() {
  let old = full_machine();
  let (path, _) = backup(&old);
  let mut value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
  value["manifest"]["format_version"] = 99.into();
  fs::write(&path, value.to_string()).unwrap();
  assert!(verify(&path, None).unwrap_err().contains("newer"));
  let new = empty_machine();
  assert!(restore(&new.env(), &path, &RestoreArgs::default(), None).unwrap_err().contains("newer"));
  assert_eq!(fs::read_dir(new.data.path()).unwrap().count(), 0);
}

/// Undo puts the files and the secrets back as they were, and a second undo has nothing to do.
#[test]
fn undo_brings_back_files_and_secrets() {
  let old = full_machine();
  let (path, _) = backup(&old);
  let new = empty_machine();
  put(&new.data.path().join("preferences.json"), json!({ "theme": "mine" }));
  let mut mine = Secrets::load(&new.data.path().join("secrets.json"));
  mine.set_in(&new.store, "SHORT", "", "mine").unwrap();
  mine.set_in(&new.store, "LOCAL", "", "keep me").unwrap();
  // The backup replaces SHORT and adds more.
  let args = RestoreArgs { on_conflict: OnConflict::Replace, ..RestoreArgs::default() };
  let done = restore(&new.env(), &path, &args, Some("correct horse battery")).unwrap();
  assert_eq!((done.secrets_added, done.secrets_replaced), (2, 1));
  assert!(done.report.restore_point.is_some());
  let after = Secrets::load(&new.data.path().join("secrets.json"));
  assert_eq!(after.values_in(&new.store, new.data.path()).iter().find(|entry| entry.name == "SHORT").unwrap().value, "one");
  let undone = undo(&new.env()).unwrap();
  assert!(undone.secrets.is_some());
  assert_eq!(get(&new.data.path().join("preferences.json"))["theme"], "mine");
  assert!(!new.data.path().join("projects.json").exists());
  let before = Secrets::load(&new.data.path().join("secrets.json"));
  let names: Vec<&str> = before.items.iter().map(|item| item.name.as_str()).collect();
  assert!(names.contains(&"SHORT") && names.contains(&"LOCAL") && !names.contains(&"BIG") && !names.contains(&"LONG"), "{names:?}");
  assert_eq!(before.values_in(&new.store, new.data.path()).iter().find(|entry| entry.name == "SHORT").unwrap().value, "mine");
  assert!(undo(&new.env()).unwrap_err().contains("no restore"));
  // The key of the sealed copy is forgotten with the point.
  assert!(new.points.get(&undone.id).is_none());
}

/// Renamed secrets keep both values, and the dry run says which names collide before anything is stored.
#[test]
fn secrets_can_be_renamed_instead_of_replaced() {
  let old = full_machine();
  let (path, _) = backup(&old);
  let new = empty_machine();
  let mut mine = Secrets::load(&new.data.path().join("secrets.json"));
  mine.set_in(&new.store, "SHORT", "", "mine").unwrap();
  let preview = restore(&new.env(), &path, &RestoreArgs { dry_run: true, ..RestoreArgs::default() }, Some("correct horse battery")).unwrap();
  assert_eq!((preview.secrets, preview.secrets_total, preview.secrets_conflicts.clone()), ("checked", 3, vec!["SHORT".to_owned()]));
  assert!(!new.data.path().join("projects.json").exists());
  let args = RestoreArgs { on_conflict: OnConflict::Rename, ..RestoreArgs::default() };
  let done = restore(&new.env(), &path, &args, Some("correct horse battery")).unwrap();
  assert_eq!(done.secrets_renamed, vec![("SHORT".to_owned(), "SHORT_RESTORED".to_owned())]);
  let list = Secrets::load(&new.data.path().join("secrets.json"));
  let values = list.values_in(&new.store, new.data.path());
  assert_eq!(values.iter().find(|entry| entry.name == "SHORT").unwrap().value, "mine");
  assert_eq!(values.iter().find(|entry| entry.name == "SHORT_RESTORED").unwrap().value, "one");
}
