//! The optional sections of a backup: the saved versions of files (`history/<profile>`), unsaved editor drafts (`recovery/<profile>`) and
//! the saved terminal layouts (`terminals`). They are useful but large or private, so a backup holds none of them unless asked.
//!
//! History and drafts are carried as bundles of files, each as base64 under a path of at most two safe parts, so a crafted archive cannot
//! name a file outside the folder it is restored into. The limits that keep history small (files over 1 MiB and credential-like files
//! are never recorded) already apply to what is on disk, so they cannot be in a backup either.

use crate::{
  backup::Archive,
  backup_data::{profile_dir, read_object, rewrite_paths, PROFILES_FILE},
  workspace_export::portable,
  Profile, ProfileList,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Map, Value};
use std::{
  fs,
  path::{Path, PathBuf},
};

/// The most bytes of files one bundle carries; the rest is left out and the backup says so.
const MAX_BUNDLE_BYTES: u64 = 64 * 1024 * 1024;

/// Which optional data a backup includes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Extras {
  /// The saved versions of edited files.
  pub history: bool,
  /// The unsaved editor drafts.
  pub recovery: bool,
  /// The saved terminal layouts.
  pub terminals: bool,
}

impl Extras {
  /// Whether nothing optional is chosen.
  pub fn is_empty(self) -> bool {
    !(self.history || self.recovery || self.terminals)
  }
}

/// The folder a bundle kind is kept in, inside a profile's folder.
pub(crate) fn bundle_folder(kind: &str) -> Option<&'static str> {
  match kind {
    "history" => Some("local-history"),
    "recovery" => Some("editor-recovery"),
    _ => None,
  }
}

/// Whether `relative` is a file of a bundle: one or two parts of letters, digits, dots, dashes and underscores, none of them `..`.
pub(crate) fn is_bundle_path(relative: &str) -> bool {
  let parts: Vec<&str> = relative.split('/').collect();
  (1..=2).contains(&parts.len())
    && parts.iter().all(|part| {
      !part.is_empty()
        && part.len() <= 128
        && *part != ".."
        && *part != "."
        && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    })
}

/// Lists the files of a bundle folder (in it, and one level of folders below it) with their paths and sizes, in a stable order.
fn bundle_files(folder: &Path) -> Vec<(String, PathBuf, u64)> {
  let mut found = Vec::new();
  let Ok(entries) = fs::read_dir(folder) else { return found };
  let mut entries: Vec<_> = entries.flatten().collect();
  entries.sort_by_key(|entry| entry.file_name());
  for entry in entries {
    let name = entry.file_name().to_string_lossy().into_owned();
    let Ok(kind) = entry.file_type() else { continue };
    if kind.is_file() && is_bundle_path(&name) {
      found.push((name, entry.path(), entry.metadata().map_or(0, |metadata| metadata.len())));
    } else if kind.is_dir() && is_bundle_path(&name) {
      let Ok(inner) = fs::read_dir(entry.path()) else { continue };
      let mut inner: Vec<_> = inner.flatten().collect();
      inner.sort_by_key(|file| file.file_name());
      for file in inner {
        let relative = format!("{name}/{}", file.file_name().to_string_lossy());
        if file.file_type().is_ok_and(|kind| kind.is_file()) && is_bundle_path(&relative) {
          found.push((relative, file.path(), file.metadata().map_or(0, |metadata| metadata.len())));
        }
      }
    }
  }
  found
}

/// The profiles a backup holds: those of the archive's manifest, or every profile of the data folder when it lists none.
fn profiles_of(archive: &Archive, data_dir: &Path) -> Vec<Profile> {
  if !archive.manifest.profiles.is_empty() {
    return archive.manifest.profiles.iter().map(|entry| Profile { id: entry.id.clone(), name: entry.name.clone() }).collect();
  }
  ProfileList::load(&crate::data_file(data_dir, PROFILES_FILE)).profiles
}

/// How many bytes each chosen optional section would add, as `(section, bytes)`. A backup shows this before it is made.
pub fn estimate_extras(data_dir: &Path, only: &[String], extras: Extras) -> Vec<(String, u64)> {
  let list = ProfileList::load(&crate::data_file(data_dir, PROFILES_FILE));
  let mut sizes = Vec::new();
  for profile in list.profiles.iter().filter(|profile| only.is_empty() || only.contains(&profile.id)) {
    for (chosen, kind) in [(extras.history, "history"), (extras.recovery, "recovery")] {
      let Some(folder) = bundle_folder(kind) else { continue };
      if chosen {
        let total: u64 = bundle_files(&profile_dir(data_dir, &profile.id).join(folder)).iter().map(|(_, _, size)| size).sum();
        sizes.push((format!("{kind}/{}", profile.id), total));
      }
    }
  }
  if extras.terminals {
    let size = fs::metadata(crate::data_file(data_dir, "terminal_layouts.json")).map_or(0, |metadata| metadata.len());
    sizes.push(("terminals".to_owned(), size));
  }
  sizes
}

/// Adds the chosen optional sections to `archive`. Returns what was left out and why (never the content of a file).
pub fn add_extras(archive: &mut Archive, data_dir: &Path, home: &Path, extras: Extras) -> Vec<String> {
  let mut warnings = Vec::new();
  for profile in profiles_of(archive, data_dir) {
    for (chosen, kind) in [(extras.history, "history"), (extras.recovery, "recovery")] {
      let Some(folder) = bundle_folder(kind) else { continue };
      if !chosen {
        continue;
      }
      let mut files = Map::new();
      let mut total = 0u64;
      let mut skipped = 0usize;
      for (relative, path, size) in bundle_files(&profile_dir(data_dir, &profile.id).join(folder)) {
        // A file that does not fit in the bundle, or that cannot be read, is counted and left out.
        match fs::read(&path) {
          Ok(bytes) if total + size <= MAX_BUNDLE_BYTES => {
            total += size;
            files.insert(relative, Value::String(STANDARD.encode(bytes)));
          }
          _ => skipped += 1,
        }
      }
      if skipped > 0 {
        warnings.push(format!("{skipped} file(s) of the {kind} of the profile {} were left out (too much data or unreadable).", profile.id));
      }
      if !files.is_empty() {
        let text = serde_json::to_string(&json!({ "files": files })).unwrap_or_default();
        archive.add_section(&format!("{kind}/{}", profile.id), text);
      }
    }
  }
  if extras.terminals {
    if let Some(mut contents) = read_object(&crate::data_file(data_dir, "terminal_layouts.json"), Some(&crate::TERMINAL_LAYOUTS)) {
      rewrite_paths("terminal_layouts.json", &mut contents, &|text| portable(Path::new(text), home));
      let documents = Map::from_iter([("terminal_layouts.json".to_owned(), Value::Object(contents))]);
      archive.add_section("terminals", serde_json::to_string_pretty(&json!({ "documents": documents })).unwrap_or_default());
    }
  }
  warnings
}

/// The files of a `history` or `recovery` section, decoded, as `(relative path, bytes)`. A path that is not safe or a value that is not
/// base64 refuses the section as a whole.
pub(crate) fn bundle_of(text: &str, name: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
  let root: Value = serde_json::from_str(text).map_err(|_| format!("The section {name} is not readable."))?;
  let Some(Value::Object(files)) = root.get("files") else { return Err(format!("The section {name} holds no files.")) };
  let mut decoded = Vec::new();
  for (relative, value) in files {
    if !is_bundle_path(relative) {
      return Err(format!("The section {name} names a file that is not valid."));
    }
    let bytes =
      value.as_str().and_then(|text| STANDARD.decode(text).ok()).ok_or_else(|| format!("The section {name} holds a file that is not readable."))?;
    decoded.push((relative.clone(), bytes));
  }
  Ok(decoded)
}
