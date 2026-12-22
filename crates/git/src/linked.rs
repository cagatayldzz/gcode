//! Linked checkouts that another tool made. The app makes none, but it must not move a branch one of them holds.

use crate::commit_actions::{failure, git};
use git2::Repository;
use std::path::Path;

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
