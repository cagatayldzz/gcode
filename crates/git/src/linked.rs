//! Linked checkouts that another tool made. The app makes none, but it must not move a branch one of them holds.

use crate::commit_actions::{failure, git};
use git2::Repository;
use std::path::{Path, PathBuf};

/// Reject a branch that is checked out in another folder of the same repository.
pub(crate) fn require_branch_available(repository: &Repository, branch: &str) -> Result<(), String> {
  if !repository.is_worktree() && repository.worktrees().map_err(|error| error.to_string())?.is_empty() {
    return Ok(());
  }
  let active = repository.workdir().ok_or("The repository has no working folder.")?.canonicalize().map_err(|error| error.to_string())?;
  let output = git(&active, &["worktree", "list", "--porcelain"])?;
  if !output.status.success() {
    return Err(failure(&output, "Git could not check where the branch is in use."));
  }
  // Each checkout is a `worktree` line followed by what it holds.
  let mut folder = "";
  let listed = String::from_utf8_lossy(&output.stdout);
  for line in listed.lines() {
    if let Some(path) = line.strip_prefix("worktree ") {
      folder = if Path::new(path).canonicalize().ok().as_ref() == Some(&active) { "" } else { path };
    } else if !folder.is_empty() && line.strip_prefix("branch refs/heads/") == Some(branch) {
      return Err(format!("{branch} is in use by the Git worktree at {folder}. Remove it with `git worktree remove` to switch here."));
    }
  }
  Ok(())
}

/// The main checkout of the repository `root` is a linked worktree of; `None` for any other folder.
///
/// The link is read from both ends: a folder cannot claim to belong to a repository that does not list it, so this is safe to
/// decide trust by. Nothing of the folder is run or configured by reading it.
pub fn main_checkout(root: &Path) -> Option<PathBuf> {
  // A worktree has a file named `.git` that points to its entry inside the repository.
  let marker = root.join(".git");
  if !marker.is_file() {
    return None;
  }
  let pointer = std::fs::read_to_string(&marker).ok()?;
  let entry = root.join(pointer.strip_prefix("gitdir:")?.trim()).canonicalize().ok()?;
  let list = entry.parent().filter(|path| path.file_name().is_some_and(|name| name == "worktrees"))?;
  let common = list.parent().filter(|path| path.file_name().is_some_and(|name| name == ".git"))?;
  // The repository's own record has to name this very folder.
  let back = std::fs::read_to_string(entry.join("gitdir")).ok()?;
  let back = entry.join(back.trim()).canonicalize().ok()?;
  (back == marker.canonicalize().ok()?).then(|| common.parent().map(Path::to_path_buf))?
}
