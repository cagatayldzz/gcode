//! Saving a document never removes a field this build does not know, however deep it sits.

use serde_json::{json, Value};
use std::{fs, io, path::Path};
use ws_storage::{
  write_document, Environments, KeyOverrides, NotificationHistory, Preferences, ProfileList, ProjectList, RecentList, SshProfiles, TerminalLayouts,
  Trust, WindowPlacement, ACCOUNTS,
};

/// The name of the field a newer build added.
const FUTURE: &str = "from_the_future";

/// The object keys that are data rather than field names: nothing is added to the map that holds them.
const MAPS: [&str; 5] = ["providers", "selected", "theme_colors", "language_server_programs", "profiles_map"];

/// Adds a future field to every object of a document, but not to the maps whose keys are data.
fn add_future_fields(value: &mut Value, key: &str) {
  match value {
    Value::Object(object) => {
      // The `projects` of layouts and environments is keyed by folder, unlike the list of the same name.
      let is_map = MAPS.contains(&key) || (key == "projects" && object.keys().all(|name| name.starts_with('/')));
      for (name, inner) in object.iter_mut() {
        add_future_fields(inner, name);
      }
      if !is_map {
        object.insert(FUTURE.to_owned(), json!({ "kept": true }));
      }
    }
    Value::Array(items) => items.iter_mut().for_each(|item| add_future_fields(item, key)),
    _ => {}
  }
}

/// Writes the document with future fields, lets the build load and save it, and expects every one of them to be there still.
fn survives(document: Value, round_trip: impl FnOnce(&Path) -> io::Result<()>) {
  let folder = tempfile::tempdir().unwrap();
  let file = folder.path().join("document.json");
  fs::write(&file, serde_json::to_vec(&document).unwrap()).unwrap();
  round_trip(&file).unwrap();
  let saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
  missing(&document, &saved, "$");
}

/// Fails for the first future field of `before` that `after` lost.
fn missing(before: &Value, after: &Value, at: &str) {
  match before {
    Value::Object(object) => {
      for (name, inner) in object {
        if name == FUTURE {
          assert_eq!(after.get(name), Some(inner), "{at}.{name} was removed: {after}");
        } else if let Some(saved) = after.get(name) {
          missing(inner, saved, &format!("{at}.{name}"));
        }
      }
    }
    Value::Array(items) => {
      for (index, item) in items.iter().enumerate() {
        missing(item, &after[index], &format!("{at}[{index}]"));
      }
    }
    _ => {}
  }
}

/// A document as a newer build would have written it.
fn newer(mut document: Value) -> Value {
  add_future_fields(&mut document, "");
  document
}

#[test]
fn project_lists_keep_nested_future_fields() {
  let document = newer(json!({
    "schema_version": 1,
    "projects": [{ "path": "/work/a", "editor": { "tab_size": 4 }, "actions": [{ "name": "Build", "command": "make" }] }],
    "categories": [{ "id": "one", "name": "One" }],
  }));
  survives(document, |file| ProjectList::load(file).save(file));
}

#[test]
fn preferences_keep_nested_future_fields() {
  let document = newer(json!({
    "schema_version": 1,
    "theme_colors": { "light.text": "#000000", "light.from_later": "#ffffff" },
    "agents": {
      "providers": { "claude": { "label": "Mine" } },
      "accounts": [{ "id": "a", "agent": "claude", "name": "Work" }],
      "automations": [{ "id": "b", "name": "Nightly" }],
    },
  }));
  let folder = tempfile::tempdir().unwrap();
  let file = folder.path().join("preferences.json");
  fs::write(&file, serde_json::to_vec(&document).unwrap()).unwrap();
  Preferences::load(&file).save(&file).unwrap();
  let saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
  missing(&document, &saved, "$");
  // A color this build does not offer is a field it does not know either.
  assert_eq!(saved["theme_colors"]["light.from_later"], "#ffffff");
}

#[test]
fn the_other_documents_keep_nested_future_fields() {
  survives(newer(json!({ "profiles": [{ "id": "default", "name": "Default" }] })), |file| ProfileList::load(file).save(file));
  survives(newer(json!({ "files": [{ "profile": "default", "path": "/a" }], "projects": [] })), |file| RecentList::load(file).save(file));
  survives(newer(json!({ "projects": ["/work"], "grants": [] })), |file| Trust::load(file).save(file));
  survives(newer(json!({ "grants": [{ "secret": "TOKEN", "project": null, "process": "shell" }] })), |file| Trust::load(file).save(file));
  survives(newer(json!({ "notices": [{ "time": 1, "message": "m" }] })), |file| NotificationHistory::load(file).save(file));
  survives(newer(json!({ "bindings": [{ "action": "a::B", "keys": "cmd-b" }] })), |file| KeyOverrides::load(file).save(file));
  survives(newer(json!({ "profiles": [{ "name": "box", "host": "example.org", "port": 22 }] })), |file| SshProfiles::load(file).save(file));
  survives(newer(json!({ "x": 1.0, "y": 2.0, "width": 800.0, "height": 600.0 })), |file| WindowPlacement::load(file).unwrap().save(file));
  // The profiles and their variables are data, so only the project's own entry gets a field.
  let environments = json!({ "projects": { "/work": { "active": "default", "profiles": { "default": {} }, "from_the_future": 1 } } });
  survives(environments, |file| Environments::load(file).save(file));
  survives(
    newer(
      json!({ "projects": { "/work": { "active": 0, "tabs": [{ "columns": true, "first": { "directory": "/a" }, "second": { "directory": "/b" } }] } } }),
    ),
    |file| TerminalLayouts::load(file).save(file),
  );
  survives(newer(json!({ "accounts": [{ "provider": "github", "host": "github.com" }] })), |file| {
    write_document(file, &ACCOUNTS, json!({ "accounts": [{ "provider": "github", "host": "github.com", "organization": null }] }))
  });
}

/// What the build removed itself stays removed, and a renamed entry takes its unknown fields along.
#[test]
fn removed_entries_stay_removed_and_renamed_ones_keep_their_fields() {
  let folder = tempfile::tempdir().unwrap();
  let file = folder.path().join("projects.json");
  fs::write(&file, serde_json::to_vec(&newer(json!({ "projects": [{ "path": "/a" }, { "path": "/b" }] }))).unwrap()).unwrap();
  let mut list = ProjectList::load(&file);
  assert!(list.relocate(Path::new("/b"), Path::new("/c")));
  list.save(&file).unwrap();
  let saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
  assert_eq!(saved["projects"][1]["path"], "/c");
  assert!(saved["projects"][1].get(FUTURE).is_some());
  list.remove(Path::new("/a"));
  list.save(&file).unwrap();
  let saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
  assert_eq!(saved["projects"].as_array().unwrap().len(), 1);
  assert_eq!(saved["projects"][0]["path"], "/c");
}
