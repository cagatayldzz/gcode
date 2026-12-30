//! Checks the backup archive: its container (versions, hashes, unknown parts), what it collects from a data folder, and what a restore does
//! with it on another machine. Every test works in temporary folders.

use serde_json::{json, Value};
use std::{fs, path::Path};
use ws_storage::{create_backup, restore_backup, uncovered, Archive, RestoreOptions, BACKUP_FORMAT_VERSION};

/// Writes a JSON document, creating the folder.
fn put(path: &Path, value: Value) {
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(path, serde_json::to_string_pretty(&value).unwrap()).unwrap();
}

/// Reads a JSON document.
fn get(path: &Path) -> Value {
  serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// Fills a data folder with one document of every kind for the default profile and a profile named `work`, with paths under `home`.
fn populate(data: &Path, home: &Path) {
  let code = home.join("code/app").to_string_lossy().into_owned();
  put(
    &data.join("profiles.json"),
    json!({ "profiles": [{ "id": "default", "name": "Default" }, { "id": "work", "name": "Work" }], "last": "work", "schema_version": 1 }),
  );
  put(
    &data.join("preferences.json"),
    json!({ "theme": "dark", "projects_dir": home.join("code").to_string_lossy(), "favorite_commands": ["cd ~/x"], "future_key": 7 }),
  );
  put(&data.join("keybindings.json"), json!({ "overrides": [{ "command": "open", "keys": "cmd-o" }] }));
  put(
    &data.join("environments.json"),
    json!({ "projects": { code.clone(): { "active": "dev", "profiles": { "dev": { "MODE": "debug", "API_TOKEN": "abc", "PLAIN": "ghp_0123456789" } } } } }),
  );
  put(&data.join("templates.json"), json!({ "templates": [{ "name": "t", "folder": home.join("tpl").to_string_lossy() }] }));
  put(
    &data.join("ssh_profiles.json"),
    json!({ "profiles": [{ "name": "box", "host": "box", "port": 22, "identity_file": home.join(".ssh/id").to_string_lossy() }] }),
  );
  put(&data.join("extensions.json"), json!({ "enabled": ["notes"] }));
  put(&data.join("commit.json"), json!({ "api_key": "sk-plain", "model": "m", "key_ref": "ref" }));
  put(&data.join("window.json"), json!({ "x": 1, "y": 2 }));
  put(&data.join("recent.json"), json!({ "files": [{ "profile": "default", "path": format!("{code}/main.rs") }], "projects": [] }));
  put(
    &data.join("projects.json"),
    json!({
      "projects": [
        { "path": code.clone(), "name": "App", "remote_url": format!("https://octo:{}@github.com/octo/app.git", "ghp_secret"), "favorite": true },
        { "path": "/srv/gone-for-good", "name": "Gone" }
      ],
      "categories": [],
      "active": code.clone()
    }),
  );
  put(&data.join("accounts.json"), json!({ "accounts": [{ "provider": "github", "host": "github.com", "username": "octo" }] }));
  put(
    &data.join("trust.json"),
    json!({ "projects": [code.clone()], "grants": [{ "secret": "TOKEN", "project": code.clone(), "process": "agent" }] }),
  );
  put(&data.join("profiles/work/projects.json"), json!({ "projects": [{ "path": home.join("work/site").to_string_lossy() }], "categories": [] }));
  put(&data.join("profiles/work/preferences.json"), json!({ "theme": "light" }));
  // Things a backup leaves out.
  put(&data.join("notifications.json"), json!({ "items": [] }));
  fs::create_dir_all(data.join("index")).unwrap();
  fs::write(data.join("index/x.idx"), b"cache").unwrap();
  fs::write(data.join("launching"), b"1").unwrap();
}

/// Writes the sample data and creates an archive of it.
fn sample() -> (tempfile::TempDir, tempfile::TempDir, Archive) {
  let (data, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
  populate(data.path(), home.path());
  let created = create_backup(data.path(), home.path(), &[], "1.2.3", 1_700_000_000).unwrap();
  (data, home, created.archive)
}

/// Everything is in the archive, once through the file, and a restore on another machine puts it back with that machine's home folder.
#[test]
fn an_archive_round_trips_every_section_to_another_machine() {
  let (_data, home, archive) = sample();
  let file = tempfile::tempdir().unwrap();
  let path = file.path().join("out/backup.json");
  archive.write(&path).unwrap();
  let read = Archive::read(&path).unwrap();
  assert_eq!(read, archive);
  assert!(read.verify().is_ok());
  let names = read.section_names();
  for expected in
    ["profiles", "settings", "settings/default", "settings/work", "projects/default", "projects/work", "accounts/default", "trust/default"]
  {
    assert!(names.iter().any(|name| name == expected), "{expected} missing from {names:?}");
  }
  // The text of the archive carries no home folder.
  assert!(!read.to_text().contains(home.path().to_str().unwrap()));
  let (target, other_home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
  let options = RestoreOptions { apply_trust: true, ..RestoreOptions::default() };
  let report = restore_backup(&read, target.path(), other_home.path(), &options).unwrap();
  assert!(report.restored.iter().any(|name| name == "projects/work"));
  // Joined part by part: a restore writes the separator of this system, and the text is compared as it is.
  let restored_code = other_home.path().join("code").join("app");
  let code = restored_code.to_string_lossy().into_owned();
  let projects = get(&target.path().join("projects.json"));
  assert_eq!(projects["projects"][0]["path"], code.as_str());
  assert_eq!(projects["active"], code.as_str());
  assert_eq!(projects["projects"][0]["remote_url"], "https://github.com/octo/app.git");
  let preferences = get(&target.path().join("preferences.json"));
  assert_eq!(preferences["projects_dir"], other_home.path().join("code").to_str().unwrap());
  // A key this build does not know and text that only looks like a path are kept as they were.
  assert_eq!(preferences["future_key"], 7);
  assert_eq!(preferences["favorite_commands"][0], "cd ~/x");
  assert_eq!(get(&target.path().join("profiles/work/preferences.json"))["theme"], "light");
  assert_eq!(get(&target.path().join("keybindings.json"))["overrides"][0]["keys"], "cmd-o");
  assert_eq!(
    get(&target.path().join("ssh_profiles.json"))["profiles"][0]["identity_file"],
    other_home.path().join(".ssh").join("id").to_str().unwrap()
  );
  assert_eq!(get(&target.path().join("templates.json"))["templates"][0]["folder"], other_home.path().join("tpl").to_str().unwrap());
  assert_eq!(get(&target.path().join("recent.json"))["files"][0]["path"], restored_code.join("main.rs").to_str().unwrap());
  let environments = get(&target.path().join("environments.json"));
  assert!(environments["projects"][code.as_str()]["profiles"]["dev"]["MODE"] == "debug");
  // The profile of the archive is now in the list.
  assert!(fs::read_to_string(target.path().join("profiles.json")).unwrap().contains("\"work\""));
  assert_eq!(report.profiles_added, vec!["work".to_owned()]);
  drop(home);
}

/// Credential-like variables never reach the archive, and the warning names the variable but not its value.
#[test]
fn credential_like_variables_are_left_out_with_a_warning() {
  let (data, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
  populate(data.path(), home.path());
  let created = create_backup(data.path(), home.path(), &[], "1", 1).unwrap();
  let text = created.archive.to_text();
  assert!(!text.contains("API_TOKEN") && !text.contains("ghp_0123456789") && !text.contains("sk-plain") && !text.contains("ghp_secret"), "{text}");
  assert!(text.contains("MODE"));
  assert_eq!(created.warnings.len(), 2);
  assert!(created.warnings.iter().any(|warning| warning.contains("API_TOKEN")) && created.warnings.iter().any(|warning| warning.contains("PLAIN")));
  assert!(created.warnings.iter().all(|warning| !warning.contains("abc") && !warning.contains("0123456789")));
}

/// Trust and grants are shown for review and not written, unless the user decides to apply them; a project whose folder is gone is reported.
#[test]
fn trust_is_reviewed_and_never_applied_by_default() {
  let (_data, _home, archive) = sample();
  let (target, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
  let report = restore_backup(&archive, target.path(), home.path(), &RestoreOptions::default()).unwrap();
  assert!(!target.path().join("trust.json").exists());
  assert!(!report.trust_applied && !report.restored.iter().any(|name| name.starts_with("trust")));
  let review = report.trust.unwrap();
  assert_eq!(review.projects, vec![home.path().join("code/app")]);
  assert_eq!(review.missing, review.projects, "the folder does not exist on this machine");
  assert_eq!(review.grants.len(), 1);
  assert!(review.grants[0].starts_with("TOKEN for "));
  // The decision of the user writes it, privately.
  let applied = restore_backup(&archive, target.path(), home.path(), &RestoreOptions { apply_trust: true, ..RestoreOptions::default() }).unwrap();
  assert!(applied.trust_applied);
  assert_eq!(get(&target.path().join("trust.json"))["grants"][0]["secret"], "TOKEN");
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    assert_eq!(fs::metadata(target.path().join("trust.json")).unwrap().permissions().mode() & 0o777, 0o600);
  }
}

/// Projects whose folders do not exist are kept and reported, and accounts come back without a token and are listed for a new sign-in.
#[test]
fn missing_projects_and_accounts_are_reported() {
  let (_data, _home, archive) = sample();
  let (target, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
  fs::create_dir_all(home.path().join("code/app")).unwrap();
  let report = restore_backup(&archive, target.path(), home.path(), &RestoreOptions::default()).unwrap();
  assert_eq!(get(&target.path().join("projects.json"))["projects"].as_array().unwrap().len(), 2);
  assert!(report.missing_projects.iter().any(|project| project.path == Path::new("/srv/gone-for-good")));
  assert!(!report.missing_projects.iter().any(|project| project.path == home.path().join("code/app")));
  assert_eq!(report.sign_in, vec!["github github.com octo".to_owned()]);
  assert!(!fs::read_to_string(target.path().join("accounts.json")).unwrap().contains("token"));
}

/// A dry run reports and writes nothing; a section can be chosen by kind or by name; a name the archive lacks is refused.
#[test]
fn dry_runs_and_section_selection() {
  let (_data, _home, archive) = sample();
  let (target, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
  let dry = restore_backup(&archive, target.path(), home.path(), &RestoreOptions { dry_run: true, ..RestoreOptions::default() }).unwrap();
  assert!(!dry.restored.is_empty());
  assert_eq!(fs::read_dir(target.path()).unwrap().count(), 0);
  let picked =
    restore_backup(&archive, target.path(), home.path(), &RestoreOptions { sections: vec!["projects".into()], ..RestoreOptions::default() }).unwrap();
  assert_eq!(picked.restored, vec!["projects/default".to_owned(), "projects/work".to_owned()]);
  assert!(!target.path().join("preferences.json").exists());
  assert!(target.path().join("profiles/work/projects.json").exists());
  let one =
    restore_backup(&archive, target.path(), home.path(), &RestoreOptions { sections: vec!["settings/work".into()], ..RestoreOptions::default() })
      .unwrap();
  assert_eq!(one.restored, vec!["settings/work".to_owned()]);
  let error =
    restore_backup(&archive, target.path(), home.path(), &RestoreOptions { sections: vec!["nope".into()], ..RestoreOptions::default() }).unwrap_err();
  assert!(error.contains("nope"));
}

/// Only the chosen profiles are included, and an unknown profile is refused.
#[test]
fn profiles_can_be_chosen() {
  let (data, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
  populate(data.path(), home.path());
  let created = create_backup(data.path(), home.path(), &["work".to_owned()], "1", 1).unwrap();
  let names = created.archive.section_names();
  assert!(names.iter().any(|name| name == "projects/work") && !names.iter().any(|name| name == "projects/default"));
  assert!(create_backup(data.path(), home.path(), &["ghost".to_owned()], "1", 1).unwrap_err().contains("ghost"));
}

/// Every file of a data folder is carried by a section or named on the exclusion list, so a file added later cannot be forgotten.
#[test]
fn every_file_of_the_data_folder_is_accounted_for() {
  let (data, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
  populate(data.path(), home.path());
  for file in [
    "secrets.json",
    "terminal_layouts.json",
    "activity.log",
    "update-failed",
    "launching-dev",
    "preferences.json.bak",
    "trust.json.corrupt",
    "environments.json.v0.bak",
  ] {
    put(&data.path().join(file), json!({}));
  }
  for folder in ["logs", "secret-files", "editor-recovery", "local-history"] {
    fs::create_dir_all(data.path().join(folder)).unwrap();
  }
  assert_eq!(uncovered(data.path()), Vec::<String>::new());
  put(&data.path().join("new_feature.json"), json!({}));
  put(&data.path().join("profiles/work/new_thing.json"), json!({}));
  assert_eq!(uncovered(data.path()), vec!["new_feature.json".to_owned(), "profiles/work/new_thing.json".to_owned()]);
}

/// An archive of a newer format is refused, a changed section is found, and what a newer build added survives reading and writing.
#[test]
fn the_container_refuses_newer_formats_and_finds_damage() {
  let (_data, _home, archive) = sample();
  let mut value: Value = serde_json::from_str(&archive.to_text()).unwrap();
  value["manifest"]["format_version"] = (BACKUP_FORMAT_VERSION + 1).into();
  assert!(Archive::parse(&value.to_string()).unwrap_err().contains("newer"));
  assert!(Archive::parse("{}").is_err() && Archive::parse("[1]").is_err() && Archive::parse("nonsense").is_err());
  // A changed section no longer matches its hash, and nothing is written from it.
  let mut damaged: Value = serde_json::from_str(&archive.to_text()).unwrap();
  damaged["sections"]["projects/default"] = "{\"documents\":{}}".into();
  let damaged = Archive::parse(&damaged.to_string()).unwrap();
  assert!(damaged.verify().problems.iter().any(|problem| problem.contains("projects/default")));
  let target = tempfile::tempdir().unwrap();
  assert!(restore_backup(&damaged, target.path(), target.path(), &RestoreOptions::default()).is_err());
  assert_eq!(fs::read_dir(target.path()).unwrap().count(), 0);
  // A section that is listed but missing, and one that is not listed, are both problems.
  let mut missing: Value = serde_json::from_str(&archive.to_text()).unwrap();
  missing["sections"].as_object_mut().unwrap().remove("trust/default");
  missing["sections"]["extra"] = "x".into();
  let problems = Archive::parse(&missing.to_string()).unwrap().verify().problems;
  assert!(problems.iter().any(|problem| problem.contains("missing")) && problems.iter().any(|problem| problem.contains("not listed")));
  // Unknown keys and sections of a newer build are kept, and reported by a restore instead of dropped.
  let mut newer: Value = serde_json::from_str(&archive.to_text()).unwrap();
  newer["future"] = json!({ "a": 1 });
  newer["manifest"]["future_key"] = json!("kept");
  let mut parsed = Archive::parse(&newer.to_string()).unwrap();
  parsed.add_section("hologram/default", "{}".into());
  let again = Archive::parse(&parsed.to_text()).unwrap();
  let text: Value = serde_json::from_str(&again.to_text()).unwrap();
  assert_eq!((text["future"].clone(), text["manifest"]["future_key"].clone()), (json!({ "a": 1 }), json!("kept")));
  assert_eq!(again.verify().unknown_sections, vec!["hologram/default".to_owned()]);
  let report = restore_backup(&again, target.path(), target.path(), &RestoreOptions::default()).unwrap();
  assert_eq!(report.unknown_sections, vec!["hologram/default".to_owned()]);
}

/// An archive cannot place a file outside the data folder: a profile id with path parts is refused, and documents it names itself are ignored.
#[test]
fn a_crafted_archive_cannot_write_outside_the_data_folder() {
  let (_data, _home, archive) = sample();
  let target = tempfile::tempdir().unwrap();
  let mut crafted = archive.clone();
  crafted.add_section("projects/../../escape", "{\"documents\":{\"projects.json\":{}}}".into());
  assert!(restore_backup(&crafted, target.path(), target.path(), &RestoreOptions::default()).unwrap_err().contains("not valid"));
  let mut alien = archive.clone();
  alien.add_section("settings", "{\"documents\":{\"../outside.json\":{\"a\":1},\"keybindings.json\":{\"b\":2}}}".into());
  restore_backup(&alien, target.path(), target.path(), &RestoreOptions { sections: vec!["settings".into()], ..RestoreOptions::default() }).unwrap();
  assert!(!target.path().parent().unwrap().join("outside.json").exists() && !target.path().join("../outside.json").exists());
  assert_eq!(get(&target.path().join("keybindings.json"))["b"], 2);
}

/// Restoring keeps the file it replaced as a backup and never removes a profile of this machine.
#[test]
fn a_restore_keeps_replaced_files_and_local_profiles() {
  let (_data, _home, archive) = sample();
  let (target, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
  put(
    &target.path().join("profiles.json"),
    json!({ "profiles": [{ "id": "default", "name": "Default" }, { "id": "mine", "name": "Mine" }], "last": "mine" }),
  );
  put(&target.path().join("preferences.json"), json!({ "theme": "old" }));
  restore_backup(&archive, target.path(), home.path(), &RestoreOptions::default()).unwrap();
  assert_eq!(get(&target.path().join("preferences.json.bak"))["theme"], "old");
  let list = fs::read_to_string(target.path().join("profiles.json")).unwrap();
  assert!(list.contains("\"mine\"") && list.contains("\"work\""), "{list}");
}

/// Every versioned document is carried by the archive or named on the exclusion list, so a document added to the registry cannot be left out
/// of the backups by accident.
#[test]
fn every_registered_document_is_in_the_archive_or_excluded() {
  let carried = ws_storage::backup_files();
  for schema in ws_storage::SCHEMAS {
    let excluded = ws_storage::BACKUP_EXCLUDED.iter().any(|(name, _)| *name == schema.name);
    assert!(carried.contains(&schema.name) != excluded, "{} must be carried or excluded, and not both", schema.name);
  }
  // The exclusions come with a reason.
  assert!(ws_storage::BACKUP_EXCLUDED.iter().all(|(_, reason)| !reason.is_empty()));
}

/// The table of the backup guide names every file of the data folder, and what it says matches what the code does: carried files are `yes`,
/// the optional ones `optional`, the rest `no`.
#[test]
fn the_documentation_table_matches_what_a_backup_carries() {
  let guide = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/backup.md")).unwrap();
  let table: std::collections::BTreeMap<String, String> = guide
    .lines()
    .filter(|line| line.starts_with("| `"))
    .filter_map(|line| {
      let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
      Some((cells.first()?.trim_matches('`').trim_end_matches('/').to_owned(), cells.get(1)?.to_string()))
    })
    .collect();
  for file in ws_storage::backup_files() {
    assert_eq!(table.get(file).map(String::as_str), Some("yes"), "{file} is carried by a section: the guide must say `yes`");
  }
  assert_eq!(table.get("secrets.json").map(String::as_str), Some("yes"));
  for (name, reason) in ws_storage::BACKUP_EXCLUDED {
    let expected = if reason.starts_with("optional") { "optional" } else { "no" };
    assert_eq!(table.get(name).map(String::as_str), Some(expected), "{name} is excluded ({reason}): the guide must say `{expected}`");
  }
}

/// JSON sections stand in the file as JSON, other text as a string, and both come back with hashes that hold.
#[test]
fn json_sections_are_written_as_json_and_old_string_sections_are_still_read() {
  let mut archive = Archive::new("1", 1, Vec::new());
  archive.add_section("settings", r#"{"documents":{"window.json":{"width":1280.5}}}"#.into());
  archive.add_section("secrets", "sealed text".into());
  let file: Value = serde_json::from_str(&archive.to_text()).unwrap();
  assert_eq!(file["sections"]["settings"]["documents"]["window.json"]["width"], 1280.5);
  assert_eq!(file["sections"]["secrets"], "sealed text");
  let read = Archive::parse(&archive.to_text()).unwrap();
  assert!(read.verify().is_ok() && read == archive);
  // A format 1 file holds the same JSON as a string, in whatever layout it was written; writing it again must not break its hash.
  let old = r#"{"manifest":{"format_version":1,"sections":[{"name":"settings","size":2,"sha256":"44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a"}]},"sections":{"settings":"{}"}}"#;
  let old = Archive::parse(old).unwrap();
  assert!(old.verify().is_ok() && Archive::parse(&old.to_text()).unwrap().verify().is_ok());
}

/// Moving a data folder preserves the archive format and routes a restore into the organized folders.
#[test]
fn organized_data_keeps_backup_sections_and_restores_into_the_new_layout() {
  let (data, home, before) = sample();
  ws_storage::organize_data_dir(data.path()).unwrap();
  let after = create_backup(data.path(), home.path(), &[], "1.2.3", 1_700_000_000).unwrap().archive;
  assert_eq!(before.section_names(), after.section_names());
  for name in before.section_names() {
    assert_eq!(before.section(&name), after.section(&name), "{name}");
  }

  let target = tempfile::tempdir().unwrap();
  ws_storage::organize_data_dir(target.path()).unwrap();
  restore_backup(&before, target.path(), home.path(), &RestoreOptions::default()).unwrap();
  assert!(target.path().join("config/profiles.json").is_file());
  assert!(target.path().join("profiles/default/projects.json").is_file());
  assert!(target.path().join("profiles/work/projects.json").is_file());
  assert!(target.path().join("state/ui/window.json").is_file());
  assert!(!target.path().join("projects.json").exists());
  assert!(uncovered(target.path()).is_empty());
}

/// Root recovery copies move with their documents, and corrupt reads still fall back to the last good save.
#[test]
fn organized_data_recovers_json_without_root_sidecars() {
  let data = tempfile::tempdir().unwrap();
  let root = data.path();
  put(&root.join("window.json.bak"), json!({ "width": 800 }));
  fs::write(root.join("window.json"), b"corrupt").unwrap();
  put(&root.join("profiles/work/preferences.json.v0.bak"), json!({ "theme": "dark" }));
  fs::create_dir(root.join("editor-recovery")).unwrap();

  ws_storage::organize_data_dir(root).unwrap();
  ws_storage::organize_data_dir(root).unwrap();
  let window = ws_storage::data_file(root, "window.json");
  assert_eq!(window, root.join("state/ui/window.json"));
  assert_eq!(ws_storage::read_json(&window), Some(json!({ "width": 800 })));
  assert!(root.join("state/recovery/state/ui/window.json.corrupt").is_file());
  assert!(root.join("profiles/default/editor-recovery").is_dir());
  assert!(root.join("state/recovery/profiles/work/preferences.json.v0.bak").is_file());
  assert!(!root.join("window.json.bak").exists());

  ws_storage::write_json(&window, &json!({ "width": 900 })).unwrap();
  ws_storage::write_json(&window, &json!({ "width": 1000 })).unwrap();
  assert_eq!(get(&root.join("state/recovery/state/ui/window.json.bak")), json!({ "width": 900 }));
  assert!(!root.join("state/ui/window.json.bak").exists());
}

/// If both layouts contain a document, migration keeps both and does not move other data first.
#[test]
fn layout_conflicts_leave_both_versions_intact() {
  let data = tempfile::tempdir().unwrap();
  let root = data.path();
  put(&root.join("profiles.json"), json!({ "last": "legacy" }));
  put(&root.join("config/profiles.json"), json!({ "last": "existing" }));
  put(&root.join("projects.json"), json!({ "projects": [] }));

  assert_eq!(ws_storage::organize_data_dir(root).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
  assert_eq!(get(&root.join("profiles.json"))["last"], "legacy");
  assert_eq!(get(&root.join("config/profiles.json"))["last"], "existing");
  assert!(root.join("projects.json").is_file());
}

/// Restore points made before the folder move still undo changes at their current paths.
#[test]
fn a_restore_point_from_the_flat_layout_can_still_be_undone() {
  let data = tempfile::tempdir().unwrap();
  let root = data.path();
  put(&root.join("preferences.json"), json!({ "theme": "dark" }));
  let point = ws_storage::begin_restore_point(root, &["preferences.json".into()], 1_700_000_000).unwrap();
  put(&root.join("preferences.json"), json!({ "theme": "light" }));
  ws_storage::finish_restore_point(root, &point.id).unwrap();
  ws_storage::organize_data_dir(root).unwrap();
  ws_storage::undo_restore(root).unwrap();
  assert_eq!(get(&root.join("profiles/default/preferences.json"))["theme"], "dark");
  assert!(!root.join("preferences.json").exists());
}
