//! What goes into the sections of a backup archive and how a restore puts it back. Documents are read through the schema registry
//! (so versions are migrated and retired keys are gone) and kept as JSON, so a key this build does not know travels with its document.
//!
//! Sections: `profiles`; `settings` (the documents shared by every profile); and per profile `settings/<id>`, `projects/<id>`,
//! `accounts/<id>` and `trust/<id>`. The sealed `secrets` section is added by the hosting crate, which owns the Keychain.

use crate::{
  backup::{Archive, ProfileEntry},
  workspace_export::{clean_url, portable},
  Profile, ProfileList, Schema,
};
use serde_json::{json, Map, Value};
use std::{
  collections::BTreeSet,
  fs,
  path::{Path, PathBuf},
};

/// A document of the data folder that a backup carries.
pub(crate) struct Document {
  /// The name of the file.
  pub(crate) file: &'static str,
  /// How it is versioned; `None` for a document that predates the registry.
  pub(crate) schema: Option<&'static Schema>,
}

/// The documents shared by every profile, in the `settings` section.
pub(crate) const SHARED: [Document; 8] = [
  Document { file: "keybindings.json", schema: Some(&crate::KEYBINDINGS) },
  Document { file: "environments.json", schema: Some(&crate::ENVIRONMENTS) },
  Document { file: "templates.json", schema: None },
  Document { file: "ssh_profiles.json", schema: Some(&crate::SSH_PROFILES) },
  Document { file: "extensions.json", schema: Some(&crate::EXTENSIONS) },
  Document { file: "commit.json", schema: Some(&crate::COMMIT) },
  Document { file: "window.json", schema: Some(&crate::WINDOW) },
  Document { file: "recent.json", schema: Some(&crate::RECENT) },
];

/// The document of each per-profile section kind.
pub(crate) const PER_PROFILE: [(&str, Document); 4] = [
  ("settings", Document { file: "preferences.json", schema: Some(&crate::PREFERENCES) }),
  ("projects", Document { file: "projects.json", schema: Some(&crate::PROJECTS) }),
  ("accounts", Document { file: "accounts.json", schema: Some(&crate::ACCOUNTS) }),
  ("trust", Document { file: "trust.json", schema: Some(&crate::TRUST) }),
];

/// The file of the profile list.
pub(crate) const PROFILES_FILE: &str = "profiles.json";

/// The file the secrets' names and categories are kept in; its content goes into the sealed `secrets` section.
const SECRETS_FILE: &str = "secrets.json";

/// Entries of the data folder that a backup leaves out on purpose, with the reason. A new file must be listed here or be carried by
/// a section, which a test checks.
pub const EXCLUDED: [(&str, &str); 23] = [
  ("index", "a cache that is rebuilt"),
  ("agent-accounts", "sign-ins of coding agents on this machine"),
  ("logs", "crash reports of this machine"),
  ("launching", "state of a launch in progress"),
  ("launching-dev", "state of a launch in progress"),
  ("update-failed", "state of this machine's last update"),
  ("notifications.json", "a history of this machine"),
  ("feed.json", "a history of this machine"),
  ("activity.log", "a log of this machine"),
  ("secret-files", "private copies that are made again from the Keychain"),
  ("editor-recovery", "optional: unsaved drafts, carried only when chosen (`recovery` sections)"),
  ("local-history", "optional: saved versions of files, carried only when chosen (`history` sections)"),
  ("design-history", "earlier versions of designs, kept on this machine"),
  ("restore-points", "copies made by a restore of this machine"),
  ("terminal_layouts.json", "optional: saved terminal layouts, carried only when chosen (`terminals` section)"),
  ("backup_state.json", "facts about the backups of this machine"),
  ("backup_settings.json", "the schedule and options of this machine"),
  ("backups", "the backups themselves"),
  ("r2.json", "the bucket this machine copies its backups to"),
  ("retired_sessions.json", "which session logs of this machine belonged to deleted conversations"),
  ("profile_usage.json", "the figures of the Profile page, counted again from the logs"),
  ("helper_calls.jsonl", "what this machine's background model requests used"),
  ("r2-download", "a backup fetched from the bucket to be restored"),
];

/// Whether a file of the data folder is a copy the app made while saving, never a document.
fn is_leftover(name: &str) -> bool {
  name.ends_with(".bak") || name.ends_with(".corrupt") || name.starts_with(".tmp") || name == ".DS_Store"
}

/// Lists what is in the data folder (and in the folder of each profile) that no section carries and the exclusion list does not name,
/// as paths relative to `data_dir`. Empty when everything is accounted for.
pub fn uncovered(data_dir: &Path) -> Vec<String> {
  let mut found = Vec::new();
  let documents: BTreeSet<&str> = SHARED
    .iter()
    .map(|document| document.file)
    .chain(PER_PROFILE.iter().map(|(_, document)| document.file))
    .chain([PROFILES_FILE, SECRETS_FILE])
    .collect();
  let mut check = |folder: &Path, prefix: &str, top: bool| {
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.filter_map(Result::ok) {
      let name = entry.file_name().to_string_lossy().into_owned();
      let known = documents.contains(name.as_str())
        || is_leftover(&name)
        || (top && matches!(name.as_str(), "profiles" | "config" | "state"))
        || (prefix == "config/" && name == "remote")
        || EXCLUDED.iter().any(|(excluded, _)| *excluded == name);
      if !known {
        found.push(format!("{prefix}{name}"));
      }
    }
  };
  check(data_dir, "", true);
  // Check known document locations without descending into recovery copies.
  for folder in ["config", "config/remote", "state/ui", "state/activity"] {
    check(&data_dir.join(folder), &format!("{folder}/"), false);
  }
  if let Ok(entries) = fs::read_dir(data_dir.join("profiles")) {
    for entry in entries.filter_map(Result::ok).filter(|entry| entry.path().is_dir()) {
      let id = entry.file_name().to_string_lossy().into_owned();
      check(&entry.path(), &format!("profiles/{id}/"), false);
    }
  }
  found.sort();
  found
}

/// The folder of a profile's files inside `data_dir`.
pub(crate) fn profile_dir(data_dir: &Path, id: &str) -> PathBuf {
  crate::layout::profile_dir(data_dir, id)
}

/// Reads a document as an object, migrated by its schema, without the keys the schema retired.
pub(crate) fn read_object(path: &Path, schema: Option<&Schema>) -> Option<Map<String, Value>> {
  match schema {
    Some(schema) => {
      let mut document = crate::read_document(path, schema)?;
      for key in schema.retired {
        document.remove(*key);
      }
      Some(document)
    }
    None => match crate::read_json(path)? {
      Value::Object(document) => Some(document),
      _ => None,
    },
  }
}

/// Applies `change` to a string field of an object.
fn change_field(object: &mut Map<String, Value>, key: &str, change: &dyn Fn(&str) -> String) {
  if let Some(Value::String(text)) = object.get_mut(key) {
    *text = change(text);
  }
}

/// Applies `change` to the items of an array: its strings when `field` is `None`, otherwise that field of its objects.
fn change_items(object: &mut Map<String, Value>, key: &str, field: Option<&str>, change: &dyn Fn(&str) -> String) {
  let Some(Value::Array(items)) = object.get_mut(key) else { return };
  for item in items {
    match (field, item) {
      (None, Value::String(text)) => *text = change(text),
      (Some(field), Value::Object(entry)) => change_field(entry, field, change),
      _ => {}
    }
  }
}

/// Applies `change` to the names of the entries of an object field (the path-keyed maps).
fn change_keys(object: &mut Map<String, Value>, key: &str, change: &dyn Fn(&str) -> String) {
  let Some(Value::Object(entries)) = object.get_mut(key) else { return };
  *entries = std::mem::take(entries).into_iter().map(|(name, value)| (change(&name), value)).collect();
}

/// Rewrites the paths a document holds with `change`: to the portable form when it goes into an archive, to the local form when it comes
/// out. Only the places known to hold a path are touched, so free text that happens to start with `~/` is never expanded.
pub(crate) fn rewrite_paths(file: &str, document: &mut Map<String, Value>, change: &dyn Fn(&str) -> String) {
  match file {
    "projects.json" => {
      change_items(document, "projects", Some("path"), change);
      change_field(document, "active", change);
    }
    "trust.json" => {
      change_items(document, "projects", None, change);
      change_items(document, "grants", Some("project"), change);
    }
    "environments.json" | "terminal_layouts.json" => change_keys(document, "projects", change),
    "recent.json" => {
      change_items(document, "files", Some("path"), change);
      change_items(document, "projects", Some("path"), change);
    }
    "ssh_profiles.json" => change_items(document, "profiles", Some("identity_file"), change),
    "templates.json" => change_items(document, "templates", Some("folder"), change),
    "preferences.json" => {
      change_field(document, "projects_dir", change);
      change_items(document, "language_projects", None, change);
      if let Some(Value::Object(programs)) = document.get_mut("language_server_programs") {
        for program in programs.values_mut() {
          if let Value::String(text) = program {
            *text = change(text);
          }
        }
      }
    }
    _ => {}
  }
}

/// Whether the text of a value looks like a credential: a token with a well-known prefix, a private key, or an address that carries a
/// password.
fn looks_like_credential_value(value: &str) -> bool {
  const PREFIXES: [&str; 11] = ["ghp_", "gho_", "ghs_", "github_pat_", "glpat-", "sk-", "xoxb-", "xoxp-", "AKIA", "ASIA", "AIza"];
  let value = value.trim();
  PREFIXES.iter().any(|prefix| value.starts_with(prefix))
    || value.contains("-----BEGIN")
    || (value.starts_with("eyJ") && value.matches('.').count() == 2)
    || value
      .split_once("://")
      .is_some_and(|(_, rest)| rest.split('/').next().is_some_and(|authority| authority.contains('@') && authority.contains(':')))
}

/// Takes the variables that look like credentials out of an `environments.json` document and says which, by project and name only.
/// An environment profile holds plain variables; a credential there would end up unprotected in the archive.
fn withhold_credentials(document: &mut Map<String, Value>, home: &Path) -> Vec<String> {
  let mut warnings = Vec::new();
  let Some(Value::Object(projects)) = document.get_mut("projects") else { return warnings };
  for (project, item) in projects.iter_mut() {
    let Some(Value::Object(profiles)) = item.get_mut("profiles") else { continue };
    for (profile, variables) in profiles.iter_mut() {
      let Value::Object(variables) = variables else { continue };
      let flagged: Vec<String> = variables
        .iter()
        .filter(|(name, value)| ws_activity::is_credential_name(name) || value.as_str().is_some_and(looks_like_credential_value))
        .map(|(name, _)| name.clone())
        .collect();
      for name in flagged {
        variables.remove(&name);
        warnings.push(format!(
          "The variable {name} of the environment {profile} in {} looks like a credential and was left out; keep credentials in Secrets.",
          portable(Path::new(project), home)
        ));
      }
    }
  }
  warnings
}

/// The text of a section: its documents under one key.
fn section_text(documents: Map<String, Value>) -> String {
  serde_json::to_string_pretty(&json!({ "documents": documents })).unwrap_or_default()
}

/// What creating an archive produced.
#[derive(Clone, Debug)]
pub struct Created {
  pub archive: Archive,
  /// Things the user should know about what was left out; never a secret's value.
  pub warnings: Vec<String>,
}

/// Collects the settings, projects, accounts and trust of the data folder into an archive. `only` names the profiles to include (all
/// when empty); `home` is the home folder written as `~`. The sealed secrets are added by the caller.
pub fn create(data_dir: &Path, home: &Path, only: &[String], app_version: &str, created: u64) -> Result<Created, String> {
  let list = ProfileList::load(&crate::data_file(data_dir, PROFILES_FILE));
  for id in only {
    if list.get(id).is_none() {
      return Err(format!("There is no profile {id}."));
    }
  }
  let chosen: Vec<&Profile> = list.profiles.iter().filter(|profile| only.is_empty() || only.contains(&profile.id)).collect();
  let entries = chosen.iter().map(|profile| ProfileEntry { id: profile.id.clone(), name: profile.name.clone() }).collect();
  let mut archive = Archive::new(app_version, created, entries);
  let mut warnings = Vec::new();
  let to_archive = |text: &str| portable(Path::new(text), home);
  // The profile list.
  let profiles = read_object(&crate::data_file(data_dir, PROFILES_FILE), Some(&crate::PROFILES)).unwrap_or_else(|| {
    let items: Vec<Value> = list.profiles.iter().map(|profile| json!({ "id": profile.id, "name": profile.name })).collect();
    Map::from_iter([("profiles".to_owned(), Value::Array(items)), ("last".to_owned(), list.last.clone().into())])
  });
  archive.add_section("profiles", section_text(Map::from_iter([(PROFILES_FILE.to_owned(), Value::Object(profiles))])));
  // The documents every profile shares.
  let mut shared = Map::new();
  for document in &SHARED {
    let Some(mut contents) = read_object(&crate::data_file(data_dir, document.file), document.schema) else { continue };
    if document.file == "environments.json" {
      warnings.extend(withhold_credentials(&mut contents, home));
    }
    rewrite_paths(document.file, &mut contents, &to_archive);
    shared.insert(document.file.to_owned(), Value::Object(contents));
  }
  if !shared.is_empty() {
    archive.add_section("settings", section_text(shared));
  }
  // The documents of each profile.
  for profile in chosen {
    for (kind, document) in &PER_PROFILE {
      let Some(mut contents) = read_object(&profile_dir(data_dir, &profile.id).join(document.file), document.schema) else { continue };
      rewrite_paths(document.file, &mut contents, &to_archive);
      if document.file == "projects.json" {
        change_items(&mut contents, "projects", Some("remote_url"), &clean_url);
      }
      archive.add_section(&format!("{kind}/{}", profile.id), section_text(Map::from_iter([(document.file.to_owned(), Value::Object(contents))])));
    }
  }
  Ok(Created { archive, warnings })
}

/// The documents a backup carries, by file name: what a test compares with the registry of schemas.
pub fn carried_files() -> Vec<&'static str> {
  SHARED.iter().map(|document| document.file).chain(PER_PROFILE.iter().map(|(_, document)| document.file)).chain([PROFILES_FILE]).collect()
}
