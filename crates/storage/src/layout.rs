//! On-disk paths for desktop state and the one-time move from the flat layout.

use std::{
  fs::{self, OpenOptions},
  io,
  path::{Path, PathBuf},
};

/// The marker is published only after all legacy entries have been moved.
const READY: &str = "state/layout-v1";

/// Documents and folders formerly kept at the root for the default profile.
const DEFAULT_FILES: &[&str] = &["accounts.json", "preferences.json", "projects.json", "trust.json", "feed.json", "inbox.json", "tool_servers.json"];

/// The relative path of an entry in the organized layout.
fn organized(name: &str) -> PathBuf {
  let folder = match name {
    "profiles.json"
    | "commit.json"
    | "environments.json"
    | "extensions.json"
    | "keybindings.json"
    | "templates.json"
    | "ssh_profiles.json"
    | "secrets.json"
    | "backup_settings.json"
    | "r2.json" => "config",
    "remote.json" | "remote-dev.json" | "remote-folders.json" | "push.json" => "config/remote",
    "recent.json" | "window.json" | "terminal_layouts.json" => "state/ui",
    "notifications.json" | "retired_sessions.json" | "profile_usage.json" | "helper_calls.jsonl" => "state/activity",
    "models.json" | "backup_state.json" | "push-devices.json" => "state",
    "editor-recovery" | "extension-data" | "local-history" => "profiles/default",
    name if DEFAULT_FILES.contains(&name) => "profiles/default",
    _ => "",
  };
  Path::new(folder).join(name)
}

/// Resolves an application-owned root entry; standalone legacy folders remain usable by backup and restore callers.
pub fn data_file(data: &Path, name: &str) -> PathBuf {
  let relative = organized(name);
  let target = data.join(relative);
  let legacy = data.join(name);
  if data.join(READY).is_file() || (!legacy.exists() && target.exists()) {
    target
  } else {
    legacy
  }
}

/// Returns the profile directory in an initialized or legacy data folder.
pub(crate) fn profile_dir(data: &Path, id: &str) -> PathBuf {
  if id == crate::DEFAULT_PROFILE && !data.join(READY).is_file() {
    data.to_path_buf()
  } else {
    data.join("profiles").join(id)
  }
}

/// Returns the root of an organized data path.
fn layout_root(path: &Path) -> Option<&Path> {
  path.ancestors().skip(1).find(|dir| dir.join(READY).is_file())
}

/// Locates a JSON recovery file under the layout root, or alongside a standalone document.
pub(crate) fn recovery_file(path: &Path, suffix: &str) -> PathBuf {
  if let Some(root) = layout_root(path) {
    // A profile extension can persist its own files in this tree. Only route app documents at known locations.
    if let Ok(relative) = path.strip_prefix(root) {
      let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
      let profile_document = relative.starts_with("profiles") && relative.components().count() == 3 && DEFAULT_FILES.contains(&name);
      if profile_document || (organized(name) == relative && relative.components().count() > 1) {
        return crate::files::sibling(&root.join("state/recovery").join(relative), suffix);
      }
    }
  }
  crate::files::sibling(path, suffix)
}

/// Points to the recovery files a deleted profile no longer owns.
pub(crate) fn profile_recovery_dir(data: &Path, id: &str) -> PathBuf {
  data.join("state/recovery/profiles").join(id)
}

/// Finds the current target of an older restore point, whose journal still uses the original path.
pub(crate) fn restore_target(data: &Path, relative: &str) -> PathBuf {
  let path = Path::new(relative);
  if let Some(name) = path.components().next().and_then(|component| component.as_os_str().to_str()) {
    let base = data_file(data, name);
    let rest = path.strip_prefix(name).expect("the first component is a prefix");
    return if rest.as_os_str().is_empty() { base } else { base.join(rest) };
  }
  data.join(path)
}

/// Separates an app JSON recovery file into its original document name and suffix.
fn recovery_name(name: &str) -> Option<(&str, &str)> {
  let (stem, _) = name.split_once(".json.")?;
  let (document, suffix) = name.split_at(stem.len() + ".json".len());
  let tail = suffix.strip_prefix('.')?;
  let version = tail.strip_prefix('v').and_then(|tail| tail.strip_suffix(".bak"));
  (matches!(tail, "bak" | "corrupt") || version.is_some_and(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))).then_some((document, suffix))
}

/// Moves the known entries once. A concurrent launch waits, and an interrupted move can be rerun without replacing existing data.
pub fn organize_data_dir(data: &Path) -> io::Result<()> {
  if data.join(READY).is_file() {
    return Ok(());
  }
  fs::create_dir_all(data.join("state"))?;
  let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(data.join("state/layout-v1.lock"))?;
  lock.lock()?;
  if data.join(READY).is_file() {
    return Ok(());
  }

  // Plan every move before touching any source. A manually created destination must never be overwritten.
  let mut moves = Vec::new();
  for entry in fs::read_dir(data)? {
    let entry = entry?;
    let name = entry.file_name();
    let Some(name) = name.to_str() else { continue };
    let target = if let Some((document, suffix)) = recovery_name(name) {
      let relative = organized(document);
      if relative == Path::new(document) {
        continue;
      }
      crate::files::sibling(&data.join("state/recovery").join(relative), suffix)
    } else {
      let relative = organized(name);
      if relative == Path::new(name) {
        continue;
      }
      data.join(relative)
    };
    moves.push((entry.path(), target));
  }
  let profiles = data.join("profiles");
  if profiles.is_dir() {
    for entry in fs::read_dir(&profiles)? {
      let profile = entry?;
      if !profile.file_type()?.is_dir() {
        continue;
      }
      for entry in fs::read_dir(profile.path())? {
        let entry = entry?;
        let name = entry.file_name();
        let Some((document, suffix)) = name.to_str().and_then(recovery_name) else { continue };
        if DEFAULT_FILES.contains(&document) {
          let path = data.join("state/recovery/profiles").join(profile.file_name()).join(document);
          moves.push((entry.path(), crate::files::sibling(&path, suffix)));
        }
      }
    }
  }
  moves.sort_by(|a, b| a.1.cmp(&b.1));
  for (index, (_, target)) in moves.iter().enumerate() {
    let occupied = match target.symlink_metadata() {
      Ok(_) => true,
      Err(error) if error.kind() == io::ErrorKind::NotFound => false,
      Err(error) => return Err(error),
    };
    if occupied || index > 0 && moves[index - 1].1 == *target {
      return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("Both layouts contain {}", target.display())));
    }
  }
  // These folders also serve writers that expect the parent directory to exist on first save.
  for folder in ["config/remote", "state/ui", "state/activity", "profiles/default"] {
    fs::create_dir_all(data.join(folder))?;
  }
  // Create every destination parent before moving the first document.
  for (_, target) in &moves {
    if let Some(parent) = target.parent() {
      fs::create_dir_all(parent)?;
    }
  }
  for (source, target) in moves {
    fs::rename(source, target)?;
  }
  crate::files::write_new_with_visibility(&data.join(READY), b"1\n", false)
}
