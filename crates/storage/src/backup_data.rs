//! What goes into the sections of a backup archive and how a restore puts it back. Documents are read through the schema registry
//! (so versions are migrated and retired keys are gone) and kept as JSON, so a key this build does not know travels with its document.
//!
//! Sections: `profiles`; `settings` (the documents shared by every profile); and per profile `settings/<id>`, `projects/<id>`,
//! `accounts/<id>` and `trust/<id>`. The sealed `secrets` section is added by the hosting crate, which owns the Keychain.

use crate::{
  backup::{split_name, Archive, ProfileEntry, KNOWN_KINDS, SECRETS_SECTION},
  profiles::valid_id,
  workspace_export::{clean_url, local, portable},
  Profile, ProfileList, Schema, DEFAULT_PROFILE,
};
use serde_json::{json, Map, Value};
use std::{
  collections::BTreeSet,
  fs,
  path::{Path, PathBuf},
};

/// A document of the data folder that a backup carries.
struct Document {
  /// The name of the file.
  file: &'static str,
  /// How it is versioned; `None` for a document that predates the registry.
  schema: Option<&'static Schema>,
}

/// The documents shared by every profile, in the `settings` section.
const SHARED: [Document; 8] = [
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
const PER_PROFILE: [(&str, Document); 4] = [
  ("settings", Document { file: "preferences.json", schema: Some(&crate::PREFERENCES) }),
  ("projects", Document { file: "projects.json", schema: Some(&crate::PROJECTS) }),
  ("accounts", Document { file: "accounts.json", schema: Some(&crate::ACCOUNTS) }),
  ("trust", Document { file: "trust.json", schema: Some(&crate::TRUST) }),
];

/// The file of the profile list.
const PROFILES_FILE: &str = "profiles.json";

/// The file the secrets' names and categories are kept in; its content goes into the sealed `secrets` section.
const SECRETS_FILE: &str = "secrets.json";

/// Entries of the data folder that a backup leaves out on purpose, with the reason. A new file must be listed here or be carried by
/// a section, which a test checks.
pub const EXCLUDED: [(&str, &str); 10] = [
  ("index", "a cache that is rebuilt"),
  ("logs", "crash reports of this machine"),
  ("launching", "state of a launch in progress"),
  ("launching-dev", "state of a launch in progress"),
  ("update-failed", "state of this machine's last update"),
  ("notifications.json", "a history of this machine"),
  ("activity.log", "a log of this machine"),
  ("secret-files", "private copies that are made again from the Keychain"),
  ("editor-recovery", "unsaved drafts of this machine"),
  ("local-history", "optional history, not part of the core backup"),
];

/// Terminal state that belongs to running sessions, so a backup leaves it out for now.
const TERMINAL_LAYOUTS_FILE: &str = "terminal_layouts.json";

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
    .chain([PROFILES_FILE, SECRETS_FILE, TERMINAL_LAYOUTS_FILE])
    .collect();
  let mut check = |folder: &Path, prefix: &str, top: bool| {
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.filter_map(Result::ok) {
      let name = entry.file_name().to_string_lossy().into_owned();
      let known = documents.contains(name.as_str())
        || is_leftover(&name)
        || (top && name == "profiles")
        || EXCLUDED.iter().any(|(excluded, _)| *excluded == name);
      if !known {
        found.push(format!("{prefix}{name}"));
      }
    }
  };
  check(data_dir, "", true);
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
fn profile_dir(data_dir: &Path, id: &str) -> PathBuf {
  if id == DEFAULT_PROFILE {
    data_dir.to_path_buf()
  } else {
    data_dir.join("profiles").join(id)
  }
}

/// Reads a document as an object, migrated by its schema, without the keys the schema retired.
fn read_object(path: &Path, schema: Option<&Schema>) -> Option<Map<String, Value>> {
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
fn rewrite_paths(file: &str, document: &mut Map<String, Value>, change: &dyn Fn(&str) -> String) {
  match file {
    "projects.json" => {
      change_items(document, "projects", Some("path"), change);
      change_field(document, "active", change);
    }
    "trust.json" => {
      change_items(document, "projects", None, change);
      change_items(document, "grants", Some("project"), change);
    }
    "environments.json" => change_keys(document, "projects", change),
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
  let list = ProfileList::load(&data_dir.join(PROFILES_FILE));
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
  let profiles = read_object(&data_dir.join(PROFILES_FILE), Some(&crate::PROFILES)).unwrap_or_else(|| {
    let items: Vec<Value> = list.profiles.iter().map(|profile| json!({ "id": profile.id, "name": profile.name })).collect();
    Map::from_iter([("profiles".to_owned(), Value::Array(items)), ("last".to_owned(), list.last.clone().into())])
  });
  archive.add_section("profiles", section_text(Map::from_iter([(PROFILES_FILE.to_owned(), Value::Object(profiles))])));
  // The documents every profile shares.
  let mut shared = Map::new();
  for document in &SHARED {
    let Some(mut contents) = read_object(&data_dir.join(document.file), document.schema) else { continue };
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

/// What a restore is asked to do.
#[derive(Clone, Debug, Default)]
pub struct RestoreOptions {
  /// The sections to restore: a full name (`projects/work`) or a kind (`projects`). Empty means every section.
  pub sections: Vec<String>,
  /// Report what would change and write nothing.
  pub dry_run: bool,
  /// The user's explicit decision to trust the projects and grant the secrets the archive lists. Without it they are only reported.
  pub apply_trust: bool,
}

/// The trust an archive carries, which a restore shows for review instead of applying.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TrustReview {
  /// The projects the archive trusted, as folders on this machine.
  pub projects: Vec<PathBuf>,
  /// Those of them whose folder does not exist here.
  pub missing: Vec<PathBuf>,
  /// The credential grants, each as `SECRET for PROJECT (PROCESS)`.
  pub grants: Vec<String>,
}

/// What a restore did, or with `dry_run` would do.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RestoreReport {
  /// The sections written.
  pub restored: Vec<String>,
  /// Sections of a newer build that this one left alone.
  pub unknown_sections: Vec<String>,
  /// Whether the archive has secrets that the caller still has to open with the password.
  pub secrets_pending: bool,
  /// Restored projects whose folder does not exist on this machine.
  pub missing_projects: Vec<PathBuf>,
  /// Accounts that came back without a token and need to sign in again.
  pub sign_in: Vec<String>,
  /// The trust the archive carries (`None` when it has none or its section was not selected).
  pub trust: Option<TrustReview>,
  /// Whether the trust was written, which only `apply_trust` does.
  pub trust_applied: bool,
  /// Profiles that were added to the list because the archive brought their data.
  pub profiles_added: Vec<String>,
}

/// Whether `selector` picks the section `name`: the full name, or its kind alone.
fn selects(selector: &str, name: &str) -> bool {
  selector == name || (!selector.contains('/') && split_name(name).0 == selector)
}

/// A document taken out of a section: its file name, and its content.
type Found = (&'static str, Map<String, Value>);

/// The documents of a section, keeping only those this build knows by name, so a crafted archive cannot name any other file.
fn documents_of(archive: &Archive, name: &str) -> Result<Vec<Found>, String> {
  let text = archive.section(name).ok_or_else(|| format!("The backup has no section {name}."))?;
  let root: Value = serde_json::from_str(text).map_err(|_| format!("The section {name} is not readable."))?;
  let Some(Value::Object(documents)) = root.get("documents") else { return Err(format!("The section {name} holds no documents.")) };
  let (kind, _) = split_name(name);
  let allowed: Vec<&'static str> = match name {
    "profiles" => vec![PROFILES_FILE],
    "settings" => SHARED.iter().map(|document| document.file).collect(),
    _ => PER_PROFILE.iter().filter(|(section_kind, _)| *section_kind == kind).map(|(_, document)| document.file).collect(),
  };
  let mut found = Vec::new();
  for file in allowed {
    if let Some(Value::Object(contents)) = documents.get(file) {
      found.push((file, contents.clone()));
    }
  }
  Ok(found)
}

/// Writes one restored document: private to the user when it holds trust or a key reference, otherwise through the safe JSON writer
/// that keeps the replaced file as `<name>.bak`.
fn write_document_file(path: &Path, file: &str, contents: Map<String, Value>) -> Result<(), String> {
  let value = Value::Object(contents);
  let result = if file == "trust.json" || file == "commit.json" {
    let text = serde_json::to_string_pretty(&value).map_err(|error| error.to_string())? + "\n";
    path.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| crate::write_private(path, text.as_bytes()))
  } else {
    crate::write_json(path, &value)
  };
  result.map_err(|error| format!("Could not write {file}: {error}"))
}

/// The strings of an array field of an object.
fn strings_of(object: &Map<String, Value>, key: &str) -> Vec<String> {
  object.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(|item| item.as_str().map(str::to_owned)).collect()
}

/// Whether a folder is certainly gone (a folder that cannot be read for another reason is not counted).
fn is_gone(path: &Path) -> bool {
  matches!(fs::metadata(path), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
}

/// Puts the selected sections of `archive` back into `data_dir` for the machine whose home folder is `home`.
///
/// The archive is verified first and nothing is written if it is damaged. Documents replace the ones in the data folder (the replaced
/// file stays as `<name>.bak`). The trust and credential grants are never applied unless `options.apply_trust` says the user decided
/// so, and accounts come back without tokens. The `secrets` section is not handled here: the report says whether it is pending.
pub fn restore(archive: &Archive, data_dir: &Path, home: &Path, options: &RestoreOptions) -> Result<RestoreReport, String> {
  let verification = archive.verify();
  if !verification.is_ok() {
    return Err(verification.problems.join(" "));
  }
  let names = archive.section_names();
  for selector in &options.sections {
    if !names.iter().any(|name| selects(selector, name)) {
      return Err(format!("The backup has no section {selector}."));
    }
  }
  let mut report = RestoreReport::default();
  let from_archive = |text: &str| local(text, home).to_string_lossy().into_owned();
  let mut needed_profiles: Vec<String> = Vec::new();
  for name in names.iter().filter(|name| options.sections.is_empty() || options.sections.iter().any(|selector| selects(selector, name))) {
    let (kind, profile) = split_name(name);
    if !KNOWN_KINDS.contains(&kind) {
      report.unknown_sections.push(name.clone());
      continue;
    }
    if name == SECRETS_SECTION {
      report.secrets_pending = true;
      continue;
    }
    // A profile id names a folder, so an id that could leave the data folder is refused.
    if profile.is_some_and(|profile| !valid_id(profile)) {
      return Err(format!("The section {name} names a profile that is not valid."));
    }
    let target = profile.map_or_else(|| data_dir.to_path_buf(), |id| profile_dir(data_dir, id));
    let mut written = false;
    for (file, mut contents) in documents_of(archive, name)? {
      rewrite_paths(file, &mut contents, &from_archive);
      match kind {
        // The profile list is merged below, never replaced: the profiles of this machine stay.
        "profiles" => {
          written = true;
          continue;
        }
        "projects" => {
          for path in contents.get("projects").and_then(Value::as_array).into_iter().flatten().filter_map(|item| item.get("path")?.as_str()) {
            if is_gone(Path::new(path)) && !report.missing_projects.iter().any(|known| known == Path::new(path)) {
              report.missing_projects.push(PathBuf::from(path));
            }
          }
        }
        "accounts" => {
          for item in contents.get("accounts").and_then(Value::as_array).into_iter().flatten() {
            let text = |key: &str| item.get(key).and_then(Value::as_str).unwrap_or_default();
            report.sign_in.push(format!("{} {} {}", text("provider"), text("host"), text("username")).trim().to_owned());
          }
        }
        "trust" => {
          let projects: Vec<PathBuf> = strings_of(&contents, "projects").into_iter().map(PathBuf::from).collect();
          let grants = contents
            .get("grants")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|grant| {
              let text = |key: &str| grant.get(key).and_then(Value::as_str);
              format!(
                "{} for {} ({})",
                text("secret").unwrap_or("?"),
                text("project").unwrap_or("every trusted project"),
                text("process").unwrap_or("every process")
              )
            })
            .collect();
          let missing = projects.iter().filter(|project| is_gone(project)).cloned().collect();
          report.trust = Some(TrustReview { projects, missing, grants });
          // Trust is a decision of the person on this machine: without it, the document is shown and not written.
          if !options.apply_trust {
            continue;
          }
          report.trust_applied = true;
        }
        _ => {}
      }
      if !options.dry_run {
        write_document_file(&target.join(file), file, contents)?;
      }
      written = true;
    }
    if written {
      report.restored.push(name.clone());
    }
    if let Some(profile) = profile.filter(|profile| *profile != DEFAULT_PROFILE) {
      if written && !needed_profiles.iter().any(|known| known == profile) {
        needed_profiles.push(profile.to_owned());
      }
    }
  }
  // The profiles the restored data belongs to must be in the list, or their folders would never be opened. The profiles of the archive
  // that the list lacks are added when the list itself is restored; the local ones are never removed or renamed.
  let wanted_all = report.restored.iter().any(|name| name == "profiles");
  let mut list = ProfileList::load(&data_dir.join(PROFILES_FILE));
  for entry in &archive.manifest.profiles {
    let needed = wanted_all || needed_profiles.contains(&entry.id);
    if needed && valid_id(&entry.id) && list.get(&entry.id).is_none() {
      list.profiles.push(Profile { id: entry.id.clone(), name: entry.name.clone() });
      report.profiles_added.push(entry.id.clone());
    }
  }
  if !report.profiles_added.is_empty() && !options.dry_run {
    list.save(&data_dir.join(PROFILES_FILE)).map_err(|error| format!("Could not write the profile list: {error}"))?;
  }
  Ok(report)
}
