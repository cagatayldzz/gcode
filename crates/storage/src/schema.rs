//! Versions the JSON documents the app keeps: the registry of their schemas, their ordered migrations, and the reading and
//! writing that applies both.

use crate::shapes::{carry_unknown, Shape};
use serde_json::{Map, Value};
use std::{io, path::Path};

/// The key a document stores its schema version under. A file without it was written before versions existed (version 0).
pub const VERSION_KEY: &str = "schema_version";

/// One step from a version to the next. It works on the document in memory and must give the same result when run again on its
/// own output, because a document is migrated on every read until something saves it.
pub type Migration = fn(&mut Map<String, Value>);

/// How one persisted document is versioned.
#[derive(Debug)]
pub struct Schema {
  /// The name of the file.
  pub name: &'static str,
  /// `migrations[n]` turns version `n` into version `n + 1`, so their count is the current version.
  pub migrations: &'static [Migration],
  /// Keys an earlier version wrote that must never be carried over into a saved document.
  pub retired: &'static [&'static str],
  /// The top-level fields that hold objects, with their layout, so that unknown fields inside them survive a save.
  pub nested: &'static [(&'static str, Shape)],
}

// The version follows from the migrations.
impl Schema {
  /// The version this build writes.
  pub fn version(&self) -> u64 {
    self.migrations.len() as u64
  }
}

// The first version of most documents only adds the version number, so there is nothing to change.
fn stamp_only(_: &mut Map<String, Value>) {}

// The oldest project lists held plain paths; version 1 makes every entry an object.
fn projects_as_objects(root: &mut Map<String, Value>) {
  if let Some(Value::Array(items)) = root.get_mut("projects") {
    for item in items {
      if item.is_string() {
        let path = item.take();
        *item = Value::Object(Map::from_iter([("path".to_owned(), path)]));
      }
    }
  }
}

// The layouts of the nested values. Every field a build writes is listed: one that is missing here would come back after being removed.
const PROJECT_FIELDS: Shape = Shape::Fields(&[
  ("path", Shape::Value),
  ("category", Shape::Value),
  ("name", Shape::Value),
  ("icon", Shape::Value),
  ("color", Shape::Value),
  ("favorite", Shape::Value),
  ("listed", Shape::Value),
  ("pinned", Shape::Value),
  ("disabled_assistants", Shape::Value),
  ("favorite_branches", Shape::Value),
  ("pinned_branches", Shape::Value),
  ("bookmarked_commits", Shape::Value),
  ("remote_url", Shape::Value),
  ("folders", Shape::Value),
  (
    "editor",
    Shape::Fields(&[("tab_size", Shape::Value), ("hard_tabs", Shape::Value), ("line_endings", Shape::Value), ("format_on_save", Shape::Value)]),
  ),
  (
    "actions",
    Shape::Items(&["name"], &Shape::Fields(&[("name", Shape::Value), ("icon", Shape::Value), ("command", Shape::Value), ("right", Shape::Value)])),
  ),
]);
const CATEGORY_FIELDS: Shape = Shape::Fields(&[("id", Shape::Value), ("name", Shape::Value), ("collapsed", Shape::Value)]);
const PROVIDER_FIELDS: Shape = Shape::Fields(&[
  ("disabled", Shape::Value),
  ("label", Shape::Value),
  ("command", Shape::Value),
  ("model", Shape::Value),
  ("effort", Shape::Value),
  ("prompt_flag", Shape::Value),
  ("resume_flag", Shape::Value),
]);
const ACCOUNT_FIELDS: Shape = Shape::Fields(&[("id", Shape::Value), ("agent", Shape::Value), ("name", Shape::Value)]);
const AUTOMATION_FIELDS: Shape = Shape::Fields(&[
  ("id", Shape::Value),
  ("name", Shape::Value),
  ("project", Shape::Value),
  ("agent", Shape::Value),
  ("prompt", Shape::Value),
  ("every", Shape::Value),
  ("enabled", Shape::Value),
  ("last_run", Shape::Value),
  ("once", Shape::Value),
  ("completed", Shape::Value),
  ("model", Shape::Value),
  ("effort", Shape::Value),
  ("same_conversation", Shape::Value),
  ("conversation", Shape::Value),
  ("zone", Shape::Value),
  ("at", Shape::Value),
]);
const DELETED_FIELDS: Shape = Shape::Fields(&[("id", Shape::Value), ("name", Shape::Value), ("deleted", Shape::Value)]);
const AGENT_FIELDS: Shape = Shape::Fields(&[
  ("default_agent", Shape::Value),
  ("mode", Shape::Value),
  ("plan", Shape::Value),
  ("chat", Shape::Value),
  ("favorites", Shape::Value),
  ("providers", Shape::Entries(&PROVIDER_FIELDS)),
  ("accounts", Shape::Items(&["id"], &ACCOUNT_FIELDS)),
  ("selected", Shape::Value),
  ("automations", Shape::Items(&["id"], &AUTOMATION_FIELDS)),
  ("deleted_automations", Shape::Items(&["id"], &DELETED_FIELDS)),
]);
const PROFILE_FIELDS: Shape = Shape::Fields(&[("id", Shape::Value), ("name", Shape::Value)]);
const RECENT_FIELDS: Shape = Shape::Fields(&[("profile", Shape::Value), ("path", Shape::Value)]);
const GRANT_FIELDS: Shape = Shape::Fields(&[("secret", Shape::Value), ("project", Shape::Value), ("process", Shape::Value)]);
const HOSTING_FIELDS: Shape = Shape::Fields(&[
  ("provider", Shape::Value),
  ("host", Shape::Value),
  ("organization", Shape::Value),
  ("username", Shape::Value),
  ("issue", Shape::Value),
]);
const NOTICE_FIELDS: Shape = Shape::Fields(&[("time", Shape::Value), ("message", Shape::Value)]);
const BINDING_FIELDS: Shape = Shape::Fields(&[("action", Shape::Value), ("keys", Shape::Value)]);
const SSH_FIELDS: Shape =
  Shape::Fields(&[("name", Shape::Value), ("host", Shape::Value), ("user", Shape::Value), ("port", Shape::Value), ("identity_file", Shape::Value)]);
const ENVIRONMENT_FIELDS: Shape = Shape::Fields(&[("active", Shape::Value), ("profiles", Shape::Value)]);
// A node is a pane or a split, and a split holds two more nodes, so the layout refers to itself.
static NODE_FIELDS: Shape = Shape::Fields(&[
  ("directory", Shape::Value),
  ("columns", Shape::Value),
  ("first", Shape::Same(&NODE_FIELDS)),
  ("second", Shape::Same(&NODE_FIELDS)),
]);
const LAYOUT_FIELDS: Shape = Shape::Fields(&[("active", Shape::Value), ("tabs", Shape::Items(&[], &Shape::Same(&NODE_FIELDS)))]);

/// `preferences.json`.
pub const PREFERENCES: Schema = Schema {
  name: "preferences.json",
  migrations: &[stamp_only],
  retired: &["experiments", "archive_done_chats", "hide_status_footer"],
  nested: &[("agents", AGENT_FIELDS), ("theme_colors", Shape::Known(crate::theme_colors::is_key))],
};
/// `projects.json`.
pub const PROJECTS: Schema = Schema {
  name: "projects.json",
  migrations: &[projects_as_objects],
  retired: &[],
  nested: &[("projects", Shape::Items(&["path"], &PROJECT_FIELDS)), ("categories", Shape::Items(&["id"], &CATEGORY_FIELDS))],
};
/// `profiles.json`.
pub const PROFILES: Schema =
  Schema { name: "profiles.json", migrations: &[stamp_only], retired: &[], nested: &[("profiles", Shape::Items(&["id"], &PROFILE_FIELDS))] };
/// `window.json`.
pub const WINDOW: Schema = Schema { name: "window.json", migrations: &[stamp_only], retired: &[], nested: &[] };
/// `recent.json`.
pub const RECENT: Schema = Schema {
  name: "recent.json",
  migrations: &[stamp_only],
  retired: &[],
  nested: &[("files", Shape::Items(&["profile", "path"], &RECENT_FIELDS)), ("projects", Shape::Items(&["profile", "path"], &RECENT_FIELDS))],
};
/// `trust.json`.
pub const TRUST: Schema = Schema {
  name: "trust.json",
  migrations: &[stamp_only],
  retired: &[],
  nested: &[("grants", Shape::Items(&["secret", "project", "process"], &GRANT_FIELDS))],
};
/// `accounts.json`.
pub const ACCOUNTS: Schema = Schema {
  name: "accounts.json",
  migrations: &[stamp_only],
  retired: &[],
  nested: &[("accounts", Shape::Items(&["provider", "host", "organization"], &HOSTING_FIELDS))],
};
/// `extensions.json`.
pub const EXTENSIONS: Schema = Schema { name: "extensions.json", migrations: &[stamp_only], retired: &[], nested: &[] };
/// `notifications.json`.
pub const NOTIFICATIONS: Schema = Schema {
  name: "notifications.json",
  migrations: &[stamp_only],
  retired: &[],
  nested: &[("notices", Shape::Items(&["time", "message"], &NOTICE_FIELDS))],
};
/// `keybindings.json`.
pub const KEYBINDINGS: Schema =
  Schema { name: "keybindings.json", migrations: &[stamp_only], retired: &[], nested: &[("bindings", Shape::Items(&["action"], &BINDING_FIELDS))] };
/// `ssh_profiles.json`.
pub const SSH_PROFILES: Schema =
  Schema { name: "ssh_profiles.json", migrations: &[stamp_only], retired: &[], nested: &[("profiles", Shape::Items(&["name"], &SSH_FIELDS))] };
/// `environments.json`.
pub const ENVIRONMENTS: Schema =
  Schema { name: "environments.json", migrations: &[stamp_only], retired: &[], nested: &[("projects", Shape::Entries(&ENVIRONMENT_FIELDS))] };
/// `terminal_layouts.json`.
pub const TERMINAL_LAYOUTS: Schema =
  Schema { name: "terminal_layouts.json", migrations: &[stamp_only], retired: &[], nested: &[("projects", Shape::Entries(&LAYOUT_FIELDS))] };
/// `commit.json`. The plain-text key of earlier versions is retired: it lives in the credential store.
pub const COMMIT: Schema = Schema { name: "commit.json", migrations: &[stamp_only], retired: &["api_key"], nested: &[] };

/// Every versioned document. `secrets.json` is a list at its root and stays unversioned, so older builds can still read it.
pub const SCHEMAS: [&Schema; 14] = [
  &PREFERENCES,
  &PROJECTS,
  &PROFILES,
  &WINDOW,
  &RECENT,
  &TRUST,
  &ACCOUNTS,
  &EXTENSIONS,
  &COMMIT,
  &NOTIFICATIONS,
  &KEYBINDINGS,
  &SSH_PROFILES,
  &ENVIRONMENTS,
  &TERMINAL_LAYOUTS,
];

/// The version a document claims; a missing or unusable value means it predates versions.
fn version_of(document: &Map<String, Value>) -> u64 {
  document.get(VERSION_KEY).and_then(Value::as_u64).unwrap_or(0)
}

/// Brings a document that was just read up to the current version. A document from a newer build is returned as it is.
///
/// Nothing is written to `path`: the migrated document reaches the disk with the next save. When a migration changes the
/// content, the original is first copied to `<name>.v<old>.bak`, once, so an upgrade can be undone.
pub fn migrate(path: &Path, schema: &Schema, document: Map<String, Value>) -> Map<String, Value> {
  let from = version_of(&document);
  if from >= schema.version() {
    return document;
  }
  let mut migrated = document.clone();
  for step in &schema.migrations[from as usize..] {
    step(&mut migrated);
  }
  let backup = crate::layout::recovery_file(path, &format!(".v{from}.bak"));
  // Skip staging when a previous read already saved the original.
  if migrated != document && !backup.exists() {
    // Verify the bytes belong to this migration. Recovery may have read the backup or another writer may have saved the primary.
    let original = [path.to_path_buf(), crate::layout::recovery_file(path, ".bak")].into_iter().find_map(|source| {
      let bytes = std::fs::read(source).ok()?;
      let contents = serde_json::from_slice::<Map<String, Value>>(&bytes).ok()?;
      (contents == document).then_some(bytes)
    });
    if let Some(bytes) = original {
      // Publish once without following links or replacing a backup created by a concurrent reader.
      let _ = backup.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| crate::files::write_new_with_visibility(&backup, &bytes, false));
    }
  }
  migrated.insert(VERSION_KEY.to_owned(), schema.version().into());
  migrated
}

/// The version a document claims, for a caller that only has its content.
pub fn document_version(document: &Map<String, Value>) -> u64 {
  version_of(document)
}

/// Brings a document that was read from somewhere else (a backup) up to the current version, in memory only. Unlike [`migrate`] it
/// stages no file: the document is about to be written by the caller, and a document from a newer build is returned as it is.
pub fn migrate_document(schema: &Schema, document: Map<String, Value>) -> Map<String, Value> {
  let from = version_of(&document);
  if from >= schema.version() {
    return document;
  }
  let mut migrated = document;
  for step in &schema.migrations[from as usize..] {
    step(&mut migrated);
  }
  migrated.insert(VERSION_KEY.to_owned(), schema.version().into());
  migrated
}

/// Reads a document and migrates it; a missing or damaged file, or one that is not an object, gives `None`.
pub fn read_document(path: &Path, schema: &Schema) -> Option<Map<String, Value>> {
  match crate::read_json(path)? {
    Value::Object(document) => Some(migrate(path, schema, document)),
    _ => None,
  }
}

/// Completes a document about to replace the one at `path`: it is stamped with the version, and keys this build does not know,
/// at the top or inside a nested object, are carried over, so a newer build that shares the data folder does not lose its settings.
pub fn stamped(path: &Path, schema: &Schema, value: Value) -> Value {
  let Value::Object(mut document) = value else { return value };
  let mut version = schema.version();
  let existing = match std::fs::read(path) {
    Ok(bytes) => serde_json::from_slice(&bytes).ok(),
    // After quarantine, the backup is the source of fields the current build does not know.
    Err(error) if error.kind() == io::ErrorKind::NotFound && crate::layout::recovery_file(path, ".corrupt").is_file() => {
      crate::files::read_json_backup(path)
    }
    Err(_) => None,
  };
  if let Some(Value::Object(existing)) = existing {
    version = version.max(version_of(&existing));
    for (key, kept) in existing {
      if schema.retired.contains(&key.as_str()) {
        continue;
      }
      // A field this build also writes may still hold fields it does not know further in.
      match document.get_mut(&key) {
        Some(value) => {
          if let Some((_, shape)) = schema.nested.iter().find(|(name, _)| *name == key) {
            carry_unknown(value, &kept, shape);
          }
        }
        None => {
          document.insert(key, kept);
        }
      }
    }
  }
  document.insert(VERSION_KEY.to_owned(), version.into());
  Value::Object(document)
}

/// Writes a document with [`crate::write_json`] after [`stamped`] has completed it.
pub fn write_document(path: &Path, schema: &Schema, value: Value) -> io::Result<()> {
  crate::write_json(path, &stamped(path, schema, value))
}
