//! Telling a linked worktree from a repository of its own.

use std::{fs, path::PathBuf};

/// Only a folder whose `.git` file points into another repository's worktrees has a parent.
#[test]
fn a_linked_worktree_names_its_repository() {
  let directory = tempfile::tempdir().unwrap();
  let folder = directory.path();
  assert_eq!(ws_git::worktree_parent(folder), None);
  fs::write(folder.join(".git"), "gitdir: /work/atlas/.git/worktrees/topic\n").unwrap();
  assert_eq!(ws_git::worktree_parent(folder), Some(PathBuf::from("/work/atlas")));
  fs::write(folder.join(".git"), "gitdir: /work/atlas/.git/modules/library\n").unwrap();
  assert_eq!(ws_git::worktree_parent(folder), None);
}
