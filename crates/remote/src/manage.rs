//! What a phone may do to the entries of a folder: make a file or folder, move or rename one and delete one. Each change is
//! planned first, which tells what is in its way and what it touches, and applied with the revision of that plan, so that nothing
//! is done to an entry that is no longer the one the user looked at. No change ever replaces something that is there.

use crate::{browse::confined, review::fingerprint};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
  fmt::Write as _,
  fs, io,
  path::{Path, PathBuf},
  time::UNIX_EPOCH,
};

/// The most entries below a folder that are counted and go into its revision.
const TREE_LIMIT: usize = 10_000;

/// The folder of a repository's own data, which is never changed.
const GIT_DATA: &str = ".git";

/// One change to the entries of a folder. Paths are relative to that folder.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum FileChange {
  /// An empty file.
  File { path: String },
  /// An empty folder.
  Folder { path: String },
  /// A new name or place; `to` is the whole new path.
  Move { path: String, to: String },
  /// To the Trash of the computer.
  Delete { path: String },
}

// What a change is about.
impl FileChange {
  /// The entry that is moved or deleted; `None` for a change that only makes something.
  pub fn source(&self) -> Option<&str> {
    match self {
      Self::Move { path, .. } | Self::Delete { path } => Some(path),
      Self::File { .. } | Self::Folder { .. } => None,
    }
  }

  /// Where something comes to be, if anywhere.
  fn target(&self) -> Option<&str> {
    match self {
      Self::File { path } | Self::Folder { path } => Some(path),
      Self::Move { to, .. } => Some(to),
      Self::Delete { .. } => None,
    }
  }
}

/// Why a change cannot be made.
#[derive(Debug)]
pub enum ChangeError {
  /// Not there, or not inside the folder.
  Missing,
  /// Something has the name already.
  Exists,
  /// A folder cannot be moved into itself.
  Inside,
  /// The entry is not as it was planned with.
  Changed,
  /// The disk refused.
  Failed(io::Error),
}

/// The place an entry has or would have: its folder has to exist inside `root`, and the entry itself is not followed when it is a
/// link, so that the change is made to the link.
pub fn slot(root: &Path, relative: &str) -> Result<PathBuf, ChangeError> {
  let path = Path::new(relative);
  let name = path.file_name().filter(|name| !name.eq_ignore_ascii_case(GIT_DATA)).ok_or(ChangeError::Missing)?;
  let parent = path.parent().and_then(Path::to_str).unwrap_or_default();
  let parent = confined(root, parent).map_err(|_| ChangeError::Missing)?;
  if !parent.is_dir() {
    return Err(ChangeError::Missing);
  }
  Ok(parent.join(name))
}

/// Whether two paths name one entry, as two spellings of a name do on a disk that does not regard case.
fn same_entry(one: &Path, other: &Path) -> bool {
  let spelled = |path: &Path| path.to_string_lossy().to_lowercase();
  spelled(one) == spelled(other) && one.canonicalize().ok().zip(other.canonicalize().ok()).is_some_and(|(one, other)| one == other)
}

/// Adds an entry and what is below it to the text its revision is made of, without following links. Returns false once the limit
/// is reached.
fn describe(path: &Path, text: &mut String, entries: &mut usize) -> bool {
  let Ok(metadata) = path.symlink_metadata() else { return true };
  let modified = metadata.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map_or(0, |since| since.as_nanos());
  // A folder's own length and time change with things that are listed below it anyway.
  let (length, modified) = if metadata.is_dir() { (0, 0) } else { (metadata.len(), modified) };
  let _ = writeln!(text, "{}\t{length}\t{modified}", path.to_string_lossy());
  if !metadata.is_dir() {
    return true;
  }
  let mut children: Vec<PathBuf> = fs::read_dir(path).map(|read| read.filter_map(Result::ok).map(|entry| entry.path()).collect()).unwrap_or_default();
  children.sort_unstable();
  for child in children {
    if *entries == TREE_LIMIT {
      return false;
    }
    *entries += 1;
    if !describe(&child, text, entries) {
      return false;
    }
  }
  true
}

/// A name next to `target` that nothing has, such as `notes 2.txt`.
fn free_name(target: &Path, relative: &str) -> Option<String> {
  let stem = target.file_stem()?.to_string_lossy();
  let extension = target.extension().map(|extension| format!(".{}", extension.to_string_lossy())).unwrap_or_default();
  (2..100).find_map(|number| {
    let name = format!("{stem} {number}{extension}");
    let free = target.with_file_name(&name).symlink_metadata().is_err();
    free.then(|| Path::new(relative).with_file_name(&name).to_string_lossy().into_owned())
  })
}

/// What a change would meet: the conflict in its way with a name that is free, and what it touches with its revision.
pub fn plan_change(root: &Path, change: &FileChange) -> Result<Value, ChangeError> {
  let source = change.source().map(|path| slot(root, path)).transpose()?;
  let target = change.target().map(|path| slot(root, path)).transpose()?;
  let (mut text, mut entries, mut complete, mut folder) = (String::new(), 0, true, false);
  if let Some(source) = &source {
    let metadata = source.symlink_metadata().map_err(|_| ChangeError::Missing)?;
    folder = metadata.is_dir();
    complete = describe(source, &mut text, &mut entries);
  }
  let (mut conflict, mut suggestion) = (None, None);
  if let Some((target, relative)) = target.as_deref().zip(change.target()) {
    if source.as_deref().is_some_and(|source| folder && target != source && target.starts_with(source)) {
      conflict = Some("inside");
    } else if target.symlink_metadata().is_ok() && !source.as_deref().is_some_and(|source| source != target && same_entry(source, target)) {
      conflict = Some("exists");
      suggestion = free_name(target, relative);
    }
  }
  Ok(json!({
    "conflict": conflict,
    "suggestion": suggestion,
    "folder": folder,
    "entries": entries,
    "more": !complete,
    "revision": source.map(|_| fingerprint(&text)).unwrap_or_default(),
  }))
}

/// Makes a planned change. `revision` is the plan's. The application moves and deletes with what its own file list uses; `rename`
/// has to refuse a target that is there.
pub fn apply_change(
  root: &Path,
  change: &FileChange,
  revision: &str,
  rename: impl FnOnce(&Path, &Path) -> io::Result<()>,
  trash: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<Value, ChangeError> {
  let plan = plan_change(root, change)?;
  match plan["conflict"].as_str() {
    Some("inside") => return Err(ChangeError::Inside),
    Some(_) => return Err(ChangeError::Exists),
    None => {}
  }
  if plan["revision"] != revision {
    return Err(ChangeError::Changed);
  }
  let taken = |error: io::Error| match error.kind() {
    io::ErrorKind::AlreadyExists => ChangeError::Exists,
    _ => ChangeError::Failed(error),
  };
  match change {
    // Both fail when the name was taken since the plan.
    FileChange::File { path } => drop(fs::OpenOptions::new().write(true).create_new(true).open(slot(root, path)?).map_err(taken)?),
    FileChange::Folder { path } => fs::create_dir(slot(root, path)?).map_err(taken)?,
    FileChange::Move { path, to } => rename(&slot(root, path)?, &slot(root, to)?).map_err(taken)?,
    FileChange::Delete { path } => trash(&slot(root, path)?).map_err(ChangeError::Failed)?,
  }
  Ok(json!({ "path": change.target() }))
}
