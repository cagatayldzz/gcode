//! The branch of a folder, read from the files alone: opening the repository is too slow while the interface draws.

use std::{fs, path::Path};

/// The branch checked out in the repository that holds `folder`; `None` outside a repository or without a checked-out branch.
pub fn folder_branch(folder: &Path) -> Option<String> {
  // The folder may be anywhere inside the repository: the nearest `.git` above it is the one that counts.
  let (holder, git) = folder.ancestors().map(|holder| (holder, holder.join(".git"))).find(|(_, git)| git.exists())?;
  // A submodule or a linked worktree has a file that points to the Git folder, possibly relative to the folder holding it.
  let directory = match fs::read_to_string(&git) {
    Ok(pointer) => holder.join(pointer.strip_prefix("gitdir:")?.trim()),
    Err(_) => git,
  };
  let head = fs::read_to_string(directory.join("HEAD")).ok()?;
  head.trim().strip_prefix("ref: refs/heads/").map(str::to_string)
}
