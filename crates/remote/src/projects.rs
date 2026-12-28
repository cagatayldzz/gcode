//! What a phone may do to the computer's project list: the folders the user approved for new projects, the addresses it may
//! clone and the repositories it may import. The phone only picks from these; it never makes a folder of its own the target.

use std::{
  io,
  path::{Path, PathBuf},
};

/// Why a phone's request about projects is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectRefusal {
  /// The folder is not one the user approved on the computer.
  Destination,
  /// The address is not one that may be cloned.
  Address,
}

/// The kinds of address that reach another computer.
const SCHEMES: [&str; 4] = ["https://", "http://", "ssh://", "git://"];

/// The folders in which paired phones may add projects, as saved in `path`. A missing or damaged file approves nothing.
pub fn approved_folders(path: &Path) -> Vec<PathBuf> {
  let saved = ws_storage::read_json(path).unwrap_or_default();
  let folders = saved.get("folders").and_then(|folders| folders.as_array()).into_iter().flatten();
  folders.filter_map(|folder| folder.as_str().map(PathBuf::from)).collect()
}

/// Saves the approved folders.
pub fn save_approved_folders(path: &Path, folders: &[PathBuf]) -> io::Result<()> {
  let folders: Vec<_> = folders.iter().map(|folder| folder.to_string_lossy()).collect();
  ws_storage::write_json(path, &serde_json::json!({ "folders": folders }))
}

/// The approved folder a phone named, which has to be one of them exactly and still exist.
pub fn destination(approved: &[PathBuf], named: &str) -> Result<PathBuf, ProjectRefusal> {
  let found = approved.iter().find(|folder| folder.to_string_lossy() == named && folder.is_dir());
  found.cloned().ok_or(ProjectRefusal::Destination)
}

/// What to give `git clone` for the address a phone wrote, and the folder name it gets. Addresses of other computers are taken as
/// written. A repository on this computer is only cloned from a folder in `readable`, whose files the phone can read anyway.
/// Remote helpers (`ext::` and the like), which run programs, and anything that reads as an option are refused.
pub fn clone_source(address: &str, readable: &[PathBuf]) -> Result<(String, String), ProjectRefusal> {
  let address = address.trim();
  if address.starts_with('-') || address.contains("::") || address.chars().any(char::is_control) {
    return Err(ProjectRefusal::Address);
  }
  let name = ws_git::repository_name(address).filter(|name| !name.starts_with('.') && !name.contains('\\'));
  let name = name.ok_or(ProjectRefusal::Address)?;
  if SCHEMES.iter().any(|scheme| address.starts_with(scheme)) {
    return Ok((address.to_string(), name));
  }
  if address.contains("://") {
    return Err(ProjectRefusal::Address);
  }
  // `user@host:path`: a colon before the first slash, after more than a drive letter.
  if address.split('/').next().and_then(|first| first.split_once(':')).is_some_and(|(host, _)| host.len() > 1) {
    return Ok((address.to_string(), name));
  }
  let path = Path::new(address).canonicalize().ok().filter(|_| Path::new(address).is_absolute()).ok_or(ProjectRefusal::Address)?;
  let inside = readable.iter().filter_map(|folder| folder.canonicalize().ok()).any(|folder| path.starts_with(folder));
  if !inside {
    return Err(ProjectRefusal::Address);
  }
  Ok((path.to_string_lossy().into_owned(), name))
}

/// The repositories directly inside the approved folders that are not listed yet. A link that leads elsewhere is left out.
pub fn importable(approved: &[PathBuf], listed: &[PathBuf]) -> Vec<PathBuf> {
  let listed: Vec<PathBuf> = listed.iter().filter_map(|path| path.canonicalize().ok()).collect();
  let mut found = Vec::new();
  for folder in approved {
    let Ok(root) = folder.canonicalize() else { continue };
    for repository in ws_git::find_repositories(folder) {
      let Ok(real) = repository.canonicalize() else { continue };
      if real.parent() == Some(root.as_path()) && !listed.contains(&real) && !found.contains(&repository) {
        found.push(repository);
      }
    }
  }
  found
}
