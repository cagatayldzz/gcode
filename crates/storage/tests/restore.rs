//! Checks the restore beyond a plain copy: the restore point and its recovery, the preview, merging, remapping folders, archives of an
//! older build or another system, and a reader that survives damaged and hostile files. Every test works in temporary folders.

use serde_json::{json, Value};
use std::{fs, path::Path};
use ws_storage::{
  create_backup, recover_restores, restore_backup, restore_points, undo_restore, Archive, Conflicts, PointState, RestoreOptions, KEPT_RESTORE_POINTS,
  MAX_ARCHIVE_BYTES, MAX_SECTIONS,
};

/// Writes a JSON document, creating the folder.
fn put(path: &Path, value: Value) {
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(path, serde_json::to_string_pretty(&value).unwrap()).unwrap();
}

/// Reads a JSON document.
fn get(path: &Path) -> Value {
  serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// An archive of a small machine with projects, preferences, accounts and trust.
fn archive(home: &Path) -> Archive {
  let data = tempfile::tempdir().unwrap();
  let code = home.join("code/app").to_string_lossy().into_owned();
  put(&data.path().join("preferences.json"), json!({ "theme": "dark", "code_font_size": 15 }));
  put(&data.path().join("keybindings.json"), json!({ "overrides": [] }));
  put(
    &data.path().join("projects.json"),
    json!({ "projects": [{ "path": code, "name": "App", "remote_url": "https://github.com/octo/app.git" }, { "path": home.join("code/lib").to_string_lossy(), "name": "Lib" }],
            "categories": [{ "id": "work", "name": "Work", "collapsed": false }], "active": code }),
  );
  put(&data.path().join("accounts.json"), json!({ "accounts": [{ "provider": "github", "host": "github.com", "username": "octo" }] }));
  put(&data.path().join("trust.json"), json!({ "projects": [code], "grants": [] }));
  create_backup(data.path(), home, &[], "1", 1).unwrap().archive
}

/// A machine whose data already has settings and a project, to be restored over.
fn existing_machine() -> tempfile::TempDir {
  let target = tempfile::tempdir().unwrap();
  put(&target.path().join("preferences.json"), json!({ "theme": "light", "code_font_size": 11, "only_here": true }));
  put(&target.path().join("keybindings.json"), json!({ "overrides": [{ "command": "x", "keys": "a" }] }));
  put(
    &target.path().join("projects.json"),
    json!({ "projects": [{ "path": "/opt/mine", "name": "Mine" }], "categories": [], "active": "/opt/mine" }),
  );
  target
}

/// A restore that dies halfway leaves a restore point that is still being applied; the next start puts every file back.
#[test]
fn an_interrupted_restore_is_rolled_back_at_the_next_start() {
  let home = tempfile::tempdir().unwrap();
  let archive = archive(home.path());
  let target = existing_machine();
  let before: Vec<(String, Vec<u8>)> = ["preferences.json", "keybindings.json", "projects.json"]
    .iter()
    .map(|name| (name.to_string(), fs::read(target.path().join(name)).unwrap()))
    .collect();
  let options = RestoreOptions { interrupt_after: Some(2), now: 100, ..RestoreOptions::default() };
  let error = restore_backup(&archive, target.path(), home.path(), &options).unwrap_err();
  assert!(error.contains("interrupted"));
  // The data folder is in between: some files are new, and a point says the restore was not finished.
  let points = restore_points(target.path());
  assert_eq!(points.len(), 1);
  assert_eq!(points[0].state, PointState::Applying);
  assert_ne!(
    before.iter().map(|(name, bytes)| fs::read(target.path().join(name)).unwrap() == *bytes).collect::<Vec<_>>(),
    vec![true; 3],
    "the test must interrupt after something was written"
  );
  // The start of the app (or the tool) finishes the job.
  let recovered = recover_restores(target.path()).unwrap();
  assert_eq!(recovered.len(), 1);
  for (name, bytes) in &before {
    assert_eq!(&fs::read(target.path().join(name)).unwrap(), bytes, "{name} was not put back");
  }
  // Files the restore created are removed, and nothing is left to recover.
  assert!(!target.path().join("accounts.json").exists());
  assert!(recover_restores(target.path()).unwrap().is_empty());
  assert_eq!(restore_points(target.path())[0].state, PointState::Undone);
}

/// A write that fails puts every file back at once and says nothing was changed.
#[test]
fn a_failed_write_rolls_the_restore_back() {
  let home = tempfile::tempdir().unwrap();
  let archive = archive(home.path());
  let target = existing_machine();
  // A folder where a file must go cannot be replaced by the restore.
  fs::create_dir_all(target.path().join("accounts.json")).unwrap();
  let before = fs::read(target.path().join("preferences.json")).unwrap();
  let error = restore_backup(&archive, target.path(), home.path(), &RestoreOptions::default()).unwrap_err();
  assert!(error.contains("accounts.json"), "{error}");
  assert_eq!(fs::read(target.path().join("preferences.json")).unwrap(), before);
  assert_eq!(get(&target.path().join("projects.json"))["projects"][0]["name"], "Mine");
}

/// Undo puts the data back as it was before the restore; undoing twice moves on to nothing, and only the newest points are kept.
#[test]
fn undo_restores_the_previous_state_and_old_points_are_pruned() {
  let home = tempfile::tempdir().unwrap();
  let archive = archive(home.path());
  let target = existing_machine();
  let report = restore_backup(&archive, target.path(), home.path(), &RestoreOptions { now: 10, ..RestoreOptions::default() }).unwrap();
  assert!(report.restore_point.is_some());
  assert_eq!(get(&target.path().join("preferences.json"))["theme"], "dark");
  let point = undo_restore(target.path()).unwrap();
  assert_eq!(Some(point.id.clone()), report.restore_point);
  let preferences = get(&target.path().join("preferences.json"));
  assert_eq!((preferences["theme"].clone(), preferences["only_here"].clone()), (json!("light"), json!(true)));
  assert!(!target.path().join("accounts.json").exists());
  assert!(undo_restore(target.path()).unwrap_err().contains("no restore"));
  // More restores than are kept.
  for number in 0..(KEPT_RESTORE_POINTS + 2) {
    restore_backup(&archive, target.path(), home.path(), &RestoreOptions { now: 100 + number as u64, ..RestoreOptions::default() }).unwrap();
  }
  assert_eq!(restore_points(target.path()).len(), KEPT_RESTORE_POINTS);
  assert_eq!(restore_points(target.path())[0].state, PointState::Done);
}

/// A dry run and a real run build the same report, and the dry run writes nothing, not even a restore point.
#[test]
fn the_preview_is_the_report_of_the_real_run() {
  let home = tempfile::tempdir().unwrap();
  let archive = archive(home.path());
  let target = existing_machine();
  let dry = restore_backup(&archive, target.path(), home.path(), &RestoreOptions { dry_run: true, ..RestoreOptions::default() }).unwrap();
  assert!(!target.path().join("restore-points").exists() && !target.path().join("accounts.json").exists());
  assert_eq!(get(&target.path().join("preferences.json"))["theme"], "light");
  let real = restore_backup(&archive, target.path(), home.path(), &RestoreOptions::default()).unwrap();
  let strip = |mut report: ws_storage::RestoreReport| {
    report.restore_point = None;
    report
  };
  assert_eq!(strip(dry.clone()), strip(real));
  let projects = dry.previews.iter().find(|preview| preview.name == "projects/default").unwrap();
  assert_eq!((projects.mode, projects.items, projects.replaces.clone()), ("replace", 2, vec!["projects.json".to_owned()]));
  assert!(dry.previews.iter().any(|preview| preview.name == "accounts/default" && preview.items == 1 && preview.replaces.is_empty()));
}

/// A merged section keeps what is here and adds what is new; a conflict is listed and decided by the policy, and a section that is not merged
/// is replaced.
#[test]
fn merging_keeps_local_items_and_reports_conflicts() {
  let home = tempfile::tempdir().unwrap();
  let archive = archive(home.path());
  let target = existing_machine();
  // The same project exists here under another name. Its path is joined part by part, as the restore writes it, so both are one project.
  let code = home.path().join("code").join("app").to_string_lossy().into_owned();
  put(
    &target.path().join("projects.json"),
    json!({ "projects": [{ "path": "/opt/mine", "name": "Mine" }, { "path": code, "name": "Mine too" }], "categories": [], "active": "/opt/mine" }),
  );
  let merge = RestoreOptions { merge: vec!["projects".into(), "settings".into()], dry_run: true, ..RestoreOptions::default() };
  let preview = restore_backup(&archive, target.path(), home.path(), &merge).unwrap();
  assert!(preview.conflicts.iter().any(|conflict| conflict.section == "projects/default" && conflict.what.contains(&code)));
  assert!(preview.conflicts.iter().any(|conflict| conflict.what.contains("theme")));
  assert!(preview.previews.iter().any(|section| section.name == "projects/default" && section.mode == "merge"));
  restore_backup(&archive, target.path(), home.path(), &RestoreOptions { dry_run: false, ..merge.clone() }).unwrap();
  let projects = get(&target.path().join("projects.json"));
  let names: Vec<&str> = projects["projects"].as_array().unwrap().iter().map(|project| project["name"].as_str().unwrap()).collect();
  assert_eq!(names, vec!["Mine", "Mine too", "Lib"]);
  assert_eq!(projects["active"], "/opt/mine");
  assert_eq!(projects["categories"][0]["id"], "work");
  let preferences = get(&target.path().join("preferences.json"));
  assert_eq!(
    (preferences["theme"].clone(), preferences["only_here"].clone(), preferences["code_font_size"].clone()),
    (json!("light"), json!(true), json!(11))
  );
  // The archive wins when the policy says so; a section that is not merged is replaced.
  let replace = RestoreOptions { merge: vec!["projects".into()], on_conflict: Conflicts::Replace, ..RestoreOptions::default() };
  restore_backup(&archive, target.path(), home.path(), &replace).unwrap();
  assert_eq!(get(&target.path().join("projects.json"))["projects"][1]["name"], "App");
  assert_eq!(get(&target.path().join("preferences.json"))["theme"], "dark");
  assert!(get(&target.path().join("preferences.json")).get("only_here").is_none());
}

/// A projects folder with another place on this machine is remapped in one step, with either kind of separator.
// The paths of this test are written as a Unix system writes them.
#[cfg(unix)]
#[test]
fn a_changed_projects_folder_is_remapped() {
  let home = tempfile::tempdir().unwrap();
  let archive = archive(home.path());
  let target = tempfile::tempdir().unwrap();
  let options = RestoreOptions { remap: vec![("~/code".into(), "/srv/work".into())], ..RestoreOptions::default() };
  restore_backup(&archive, target.path(), home.path(), &options).unwrap();
  let projects = get(&target.path().join("projects.json"));
  assert_eq!(projects["projects"][0]["path"], "/srv/work/app");
  assert_eq!(projects["active"], "/srv/work/app");
  // A folder is matched part by part: `code-old` is not under `code`.
  let other = tempfile::tempdir().unwrap();
  let mut windows = archive.clone();
  windows.add_section(
    "projects/default",
    json!({ "documents": { "projects.json": { "projects": [{ "path": "C:\\Users\\dev\\code\\app" }, { "path": "C:\\Users\\dev\\code-old\\x" }] } } })
      .to_string(),
  );
  let options =
    RestoreOptions { sections: vec!["projects".into()], remap: vec![("C:\\Users\\dev\\code".into(), "~/work".into())], ..RestoreOptions::default() };
  let report = restore_backup(&windows, other.path(), Path::new("/home/linux"), &options).unwrap();
  let projects = get(&other.path().join("projects.json"));
  assert_eq!(projects["projects"][0]["path"], "/home/linux/work/app");
  assert_eq!(projects["projects"][1]["path"], "C:\\Users\\dev\\code-old\\x");
  assert_eq!(report.missing_projects.len(), 2);
}

/// An archive made on macOS restores under a Linux-style home, and the projects that are not there are kept with the address to clone from.
// The paths of this test are written as a Unix system writes them.
#[cfg(unix)]
#[test]
fn a_macos_archive_restores_under_a_linux_home() {
  let mac_home = Path::new("/Users/dev");
  let archive = archive(mac_home);
  assert!(!archive.to_text().contains("/Users/dev"));
  let target = tempfile::tempdir().unwrap();
  let report = restore_backup(&archive, target.path(), Path::new("/home/dev"), &RestoreOptions::default()).unwrap();
  let projects = get(&target.path().join("projects.json"));
  assert_eq!(projects["projects"][0]["path"], "/home/dev/code/app");
  assert_eq!(projects["projects"].as_array().unwrap().len(), 2);
  let app = report.missing_projects.iter().find(|project| project.path == Path::new("/home/dev/code/app")).unwrap();
  assert_eq!(app.remote_url.as_deref(), Some("https://github.com/octo/app.git"));
}

/// Settings of an older build run through the schema migrations before they are written, and a newer document is kept and reported.
#[test]
fn old_archives_are_migrated_and_newer_documents_are_reported() {
  let mut archive = Archive::new("0.0.1", 1, Vec::new());
  // The oldest project lists held plain paths and no version.
  archive.add_section("projects/default", json!({ "documents": { "projects.json": { "projects": ["/opt/a", "/opt/b"] } } }).to_string());
  archive.add_section(
    "settings/default",
    json!({ "documents": { "preferences.json": { "theme": "dark", "schema_version": 99, "from_the_future": 1 } } }).to_string(),
  );
  let target = tempfile::tempdir().unwrap();
  let report = restore_backup(&archive, target.path(), Path::new("/home/x"), &RestoreOptions::default()).unwrap();
  let projects = get(&target.path().join("projects.json"));
  assert_eq!(projects["projects"][0]["path"], "/opt/a");
  assert_eq!(projects["schema_version"], 1);
  let preferences = get(&target.path().join("preferences.json"));
  assert_eq!((preferences["schema_version"].clone(), preferences["from_the_future"].clone()), (json!(99), json!(1)));
  assert_eq!(report.newer_documents, vec!["settings/default: preferences.json".to_owned()]);
}

/// A damaged section stops a restore, unless the intact ones are asked for; `verify` says which is which.
#[test]
fn a_damaged_archive_can_be_salvaged_section_by_section() {
  let home = tempfile::tempdir().unwrap();
  let archive = archive(home.path());
  let mut value: Value = serde_json::from_str(&archive.to_text()).unwrap();
  value["sections"]["accounts/default"] = "{}".into();
  let damaged = Archive::parse(&value.to_string()).unwrap();
  let check = damaged.verify();
  assert_eq!(check.damaged, vec!["accounts/default".to_owned()]);
  assert!(check.intact.iter().any(|name| name == "projects/default") && !check.intact.iter().any(|name| name == "accounts/default"));
  let target = tempfile::tempdir().unwrap();
  let error = restore_backup(&damaged, target.path(), home.path(), &RestoreOptions::default()).unwrap_err();
  assert!(error.contains("accounts/default") && error.contains("--salvage"));
  assert_eq!(fs::read_dir(target.path()).unwrap().count(), 0);
  let report = restore_backup(&damaged, target.path(), home.path(), &RestoreOptions { salvage: true, ..RestoreOptions::default() }).unwrap();
  assert_eq!(report.damaged, vec!["accounts/default".to_owned()]);
  assert!(target.path().join("projects.json").exists() && !target.path().join("accounts.json").exists());
}

/// Flipped, truncated and reordered archives fail with an error and never write outside the data folder.
#[test]
fn flipped_truncated_and_reordered_archives_never_escape() {
  let home = tempfile::tempdir().unwrap();
  let text = archive(home.path()).to_text();
  let bytes = text.as_bytes();
  let outside = tempfile::tempdir().unwrap();
  let target = outside.path().join("data");
  fs::create_dir_all(&target).unwrap();
  // Every prefix is refused, or is the whole file.
  for length in (0..bytes.len()).step_by(37) {
    let prefix = String::from_utf8_lossy(&bytes[..length]).into_owned();
    assert!(Archive::parse(&prefix).is_err(), "a prefix of {length} bytes was accepted");
  }
  // One flipped byte is refused, found by the hashes, or changes nothing that matters; it never panics and never writes elsewhere.
  for position in (0..bytes.len()).step_by(7) {
    let mut flipped = bytes.to_vec();
    flipped[position] ^= 0x01;
    let Ok(flipped) = String::from_utf8(flipped) else { continue };
    let Ok(archive) = Archive::parse(&flipped) else { continue };
    if let Ok(report) = restore_backup(&archive, &target, home.path(), &RestoreOptions::default()) {
      assert!(report.damaged.is_empty());
    }
  }
  assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 1, "something was written next to the data folder");
  // Two sections that swapped their texts no longer match their hashes.
  let mut value: Value = serde_json::from_str(&text).unwrap();
  let (a, b) = (value["sections"]["projects/default"].clone(), value["sections"]["accounts/default"].clone());
  value["sections"]["projects/default"] = b;
  value["sections"]["accounts/default"] = a;
  let swapped = Archive::parse(&value.to_string()).unwrap();
  assert_eq!(swapped.verify().damaged.len(), 2);
  assert!(restore_backup(&swapped, &target, home.path(), &RestoreOptions::default()).is_err());
}

/// The reader refuses sizes and names that no real archive has.
#[test]
fn the_reader_has_limits() {
  let home = tempfile::tempdir().unwrap();
  let mut many = Archive::new("1", 1, Vec::new());
  for number in 0..=MAX_SECTIONS {
    many.add_section(&format!("hologram/p{number}"), "{}".into());
  }
  assert!(Archive::parse(&many.to_text()).unwrap_err().contains("more than"));
  let mut value: Value = serde_json::from_str(&archive(home.path()).to_text()).unwrap();
  for name in ["../escape", "projects/../../x", "a/b/c", "", "projects/", "pro jects"] {
    value["sections"][name] = "{}".into();
    assert!(Archive::parse(&value.to_string()).is_err(), "{name:?} was accepted");
    value["sections"].as_object_mut().unwrap().remove(name);
  }
  // A file over the limit is refused by its size, before it is read.
  let directory = tempfile::tempdir().unwrap();
  let big = directory.path().join("big.json");
  fs::File::create(&big).unwrap().set_len(MAX_ARCHIVE_BYTES + 1).unwrap();
  assert!(Archive::read(&big).unwrap_err().contains("larger"));
}

/// The saved versions, the drafts and the terminal layouts travel only when chosen, are sized before the backup, and come back byte for byte.
#[test]
fn the_optional_sections_are_off_by_default_and_come_back_when_chosen() {
  use ws_storage::{add_extras, estimate_extras, Extras};
  let (source, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
  put(&source.path().join("preferences.json"), json!({ "theme": "dark" }));
  let version: Vec<u8> = (0..=255u8).collect();
  fs::create_dir_all(source.path().join("local-history/abc123")).unwrap();
  fs::write(source.path().join("local-history/abc123/1700000000000"), &version).unwrap();
  fs::create_dir_all(source.path().join("editor-recovery")).unwrap();
  fs::write(source.path().join("editor-recovery/draft1.json"), b"{\"text\":\"unsaved\"}").unwrap();
  let code = home.path().join("code/app").to_string_lossy().into_owned();
  put(&source.path().join("terminal_layouts.json"), json!({ "projects": { code.clone(): { "tabs": [] } } }));
  let mut archive = create_backup(source.path(), home.path(), &[], "1", 1).unwrap().archive;
  assert!(archive.section_names().iter().all(|name| !name.starts_with("history") && !name.starts_with("recovery") && name != "terminals"));
  let sizes = estimate_extras(source.path(), &[], Extras { history: true, recovery: true, terminals: true });
  assert_eq!(sizes.iter().find(|(name, _)| name.starts_with("history/")).unwrap().1, 256);
  assert_eq!(sizes.len(), 3);
  assert!(add_extras(&mut archive, source.path(), home.path(), Extras { history: true, recovery: true, terminals: true }).is_empty());
  assert!(archive.verify().is_ok() && archive.section("terminals").is_some_and(|text| text.contains("~/code/app") && !text.contains(&code)));
  let (target, other_home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
  let report = restore_backup(&archive, target.path(), other_home.path(), &RestoreOptions::default()).unwrap();
  assert!(report.restored.iter().any(|name| name.starts_with("history/")) && report.restored.iter().any(|name| name == "terminals"));
  assert_eq!(fs::read(target.path().join("local-history/abc123/1700000000000")).unwrap(), version);
  assert_eq!(fs::read(target.path().join("editor-recovery/draft1.json")).unwrap(), b"{\"text\":\"unsaved\"}");
  let layouts = get(&target.path().join("terminal_layouts.json"));
  assert!(layouts["projects"].as_object().unwrap().keys().all(|key| key.starts_with(&*other_home.path().to_string_lossy())));
}

/// A crafted bundle cannot name a file outside the folder it is restored into, and a value that is not base64 refuses the section.
#[test]
fn a_crafted_bundle_cannot_write_outside_its_folder() {
  for path in ["../escape", "a/b/c", "/etc/passwd", "a/../b", "", "x y"] {
    let mut archive = Archive::new("1", 1, Vec::new());
    archive.add_section("history/default", json!({ "files": { path: "AAAA" } }).to_string());
    let target = tempfile::tempdir().unwrap();
    let outcome = restore_backup(&archive, target.path(), target.path(), &RestoreOptions::default());
    assert!(outcome.is_err(), "{path:?} must be refused");
    assert_eq!(fs::read_dir(target.path()).unwrap().count(), 0, "nothing was written for {path:?}");
  }
  let mut archive = Archive::new("1", 1, Vec::new());
  archive.add_section("recovery/default", json!({ "files": { "good": "***not base64***" } }).to_string());
  let target = tempfile::tempdir().unwrap();
  assert!(restore_backup(&archive, target.path(), target.path(), &RestoreOptions::default()).is_err());
  assert_eq!(fs::read_dir(target.path()).unwrap().count(), 0);
}
