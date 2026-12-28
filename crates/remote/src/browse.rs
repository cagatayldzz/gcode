//! What a phone can look at in a folder: its entries, the text of a file and the state of its repository. Everything only reads,
//! stays inside the folder it was asked for and is bounded in size. The application picks the folder (a listed project or a
//! conversation's), never the phone.

use crate::identity::hex;
use ring::digest;
use serde_json::{json, Value};
use std::{
  fs,
  io::Read as _,
  path::{Component, Path, PathBuf},
};

/// The most entries of one folder that are listed.
pub const FOLDER_LIMIT: usize = 2_000;

/// The most bytes of a file that are sent; the rest stays on the computer and the answer says so.
pub const FILE_LIMIT: usize = 200_000;

/// The most changed files of a repository that are listed.
const CHANGE_LIMIT: usize = 500;

/// The folder of a repository's own data, which holds addresses with credentials and is never shown.
const GIT_DATA: &str = ".git";

/// Why something could not be shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowseError {
  /// Not there, not readable, or not inside the folder that was asked for.
  Missing,
  /// A file that is not text.
  Binary,
  /// The folder is not in a repository, or its state cannot be read.
  NoRepository,
}

/// The place `relative` names below `root`. Refuses anything that leaves the folder, by its spelling or through a link.
pub(crate) fn confined(root: &Path, relative: &str) -> Result<PathBuf, BrowseError> {
  let relative = Path::new(relative);
  if relative.components().any(|part| !matches!(part, Component::Normal(_) | Component::CurDir)) {
    return Err(BrowseError::Missing);
  }
  let root = root.canonicalize().map_err(|_| BrowseError::Missing)?;
  // Resolving follows links, so what is checked below is where the reading would really happen.
  let target = root.join(relative).canonicalize().map_err(|_| BrowseError::Missing)?;
  let inside = target.strip_prefix(&root).map_err(|_| BrowseError::Missing)?;
  // Without regard to case: the filesystem of a Mac finds `.git` by any spelling, and writing there could run code.
  if inside.components().any(|part| part.as_os_str().eq_ignore_ascii_case(GIT_DATA)) {
    return Err(BrowseError::Missing);
  }
  Ok(target)
}

/// The place for a file that is not there yet, under the same rules: its folder has to exist inside `root`.
pub(crate) fn confined_new(root: &Path, relative: &str) -> Result<PathBuf, BrowseError> {
  let path = Path::new(relative);
  let name = path.file_name().filter(|name| !name.eq_ignore_ascii_case(GIT_DATA)).ok_or(BrowseError::Missing)?;
  let parent = path.parent().and_then(Path::to_str).unwrap_or_default();
  let target = confined(root, parent)?.join(name);
  // A link that leads nowhere would be written through to wherever it names.
  if fs::symlink_metadata(&target).is_ok() {
    return Err(BrowseError::Missing);
  }
  Ok(target)
}

/// The entries of a folder, folders first and each group by name.
pub fn folder(root: &Path, relative: &str) -> Result<Value, BrowseError> {
  let read = fs::read_dir(confined(root, relative)?).map_err(|_| BrowseError::Missing)?;
  let mut entries: Vec<(bool, String)> = read
    .filter_map(Result::ok)
    .filter(|entry| entry.file_name() != GIT_DATA)
    // A link is shown as what it leads to; one that leads nowhere reads as a file and fails when it is opened.
    .map(|entry| (!entry.path().is_dir(), entry.file_name().to_string_lossy().into_owned()))
    .collect();
  entries.sort_by_cached_key(|(file, name)| (*file, name.to_lowercase(), name.clone()));
  let truncated = entries.len() > FOLDER_LIMIT;
  entries.truncate(FOLDER_LIMIT);
  let entries: Vec<Value> = entries.into_iter().map(|(file, name)| json!({ "name": name, "folder": !file })).collect();
  Ok(json!({ "entries": entries, "truncated": truncated }))
}

/// The text of a file, cut after [`FILE_LIMIT`] bytes.
pub fn file(root: &Path, relative: &str) -> Result<Value, BrowseError> {
  let path = confined(root, relative)?;
  // Asked before opening: opening a pipe would wait for a writer that may never come.
  if !fs::metadata(&path).is_ok_and(|metadata| metadata.is_file()) {
    return Err(BrowseError::Missing);
  }
  let mut bytes = Vec::new();
  let file = fs::File::open(&path).map_err(|_| BrowseError::Missing)?;
  file.take(FILE_LIMIT as u64 + 1).read_to_end(&mut bytes).map_err(|_| BrowseError::Missing)?;
  let truncated = bytes.len() > FILE_LIMIT;
  bytes.truncate(FILE_LIMIT);
  if bytes.contains(&0) {
    return Err(BrowseError::Binary);
  }
  let text = match std::str::from_utf8(&bytes) {
    Ok(text) => text,
    // The cut may fall inside a character, which is then left out; anything else is not text.
    Err(error) if truncated && error.error_len().is_none() => std::str::from_utf8(&bytes[..error.valid_up_to()]).map_err(|_| BrowseError::Binary)?,
    Err(_) => return Err(BrowseError::Binary),
  };
  // The version names this text in later requests about it. A cut file has none, since positions past the cut are unknown.
  // It hashes the file's bytes, so that it is the same name an edit of the file is checked against.
  let version = (!truncated).then(|| content_version(text.as_bytes()));
  Ok(json!({ "text": text, "truncated": truncated, "version": version }))
}

/// The name of one state of a file's bytes.
pub(crate) fn content_version(bytes: &[u8]) -> String {
  hex(digest::digest(&digest::SHA256, bytes).as_ref())
}

/// The real place and the whole text of a file, for work that needs exactly what the phone was sent; no text for a longer file.
pub(crate) fn source(root: &Path, relative: &str) -> Result<Option<(PathBuf, String)>, BrowseError> {
  let answer = file(root, relative)?;
  if answer["truncated"].as_bool() != Some(false) {
    return Ok(None);
  }
  Ok(Some((confined(root, relative)?, answer["text"].as_str().ok_or(BrowseError::Missing)?.to_string())))
}

/// The branch of the folder's repository and the changed files below the folder, with paths relative to it.
pub fn git_state(root: &Path) -> Result<Value, BrowseError> {
  let summary = ws_git::summary(root).filter(|summary| summary.is_known()).ok_or(BrowseError::NoRepository)?;
  // Git names files from the top of the repository, which may lie above the folder.
  let top = ws_git::workdir_file(root, Path::new("")).and_then(|top| top.canonicalize().ok()).ok_or(BrowseError::NoRepository)?;
  let root = root.canonicalize().map_err(|_| BrowseError::Missing)?;
  let counts = ws_git::line_counts(&root);
  let mut changes = summary.changes.iter().filter_map(|change| {
    let path = top.join(&change.path);
    let inside = path.strip_prefix(&root).ok()?.to_string_lossy().into_owned();
    let (added, removed) = counts.get(&change.path).copied().unwrap_or_default();
    Some(json!({ "path": inside, "kind": change.kind.mark(), "staged": change.staged, "added": added, "removed": removed }))
  });
  let listed: Vec<Value> = changes.by_ref().take(CHANGE_LIMIT).collect();
  let truncated = changes.next().is_some();
  let sync = summary.sync.as_ref().filter(|sync| sync.upstream && sync.counts_error.is_none());
  Ok(json!({
    "branch": summary.branch,
    "ahead": sync.map(|sync| sync.ahead),
    "behind": sync.map(|sync| sync.behind),
    "changes": listed,
    "truncated": truncated,
  }))
}
