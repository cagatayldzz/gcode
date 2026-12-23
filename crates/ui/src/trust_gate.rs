//! What the user has to agree to before an assistant's process starts: trusting the project, and, once per project, full access.
//! The screen of a conversation and the workspace both ask here, so that they cannot disagree.

use crate::workspace::threads_dir;
use std::path::{Path, PathBuf};
use ws_storage::Trust;

/// What is missing before an assistant may start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Permission {
  /// The user does not trust this folder.
  Trust(PathBuf),
  /// The assistant would act without asking, which was not confirmed for this project.
  FullAccess(PathBuf),
}

/// The folder trust is recorded under: the canonical path, so a link or a changed spelling never reads as another project.
pub(crate) fn key(root: &Path) -> PathBuf {
  root.canonicalize().unwrap_or_else(|_| root.to_owned())
}

/// Whether the user trusts `root`: itself, or the repository it is a worktree of, so that a worktree is not asked about again.
pub(crate) fn trusted(trust: &Trust, root: &Path) -> bool {
  // The folder of the threads without a project is the app's own.
  root == threads_dir() || trust.is_trusted(&key(root)) || ws_git::main_checkout(root).is_some_and(|main| trust.is_trusted(&key(&main)))
}

/// What has to be agreed to before an assistant listed under `project` starts in `folder`; `None` when it may start.
pub(crate) fn needed(trust: &Trust, project: &Path, folder: &Path, unrestricted: bool) -> Option<Permission> {
  if !trusted(trust, folder) {
    // Trusting the project covers its worktrees; another folder has to be trusted itself.
    let asked = if trusted(trust, project) { folder } else { project };
    return Some(Permission::Trust(asked.to_path_buf()));
  }
  (unrestricted && !trust.full_access_confirmed(&key(project))).then(|| Permission::FullAccess(project.to_path_buf()))
}
