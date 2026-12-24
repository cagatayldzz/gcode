//! The branch of a folder, as it is read while drawing.

use std::{fs, path::Path};

/// Writes a Git folder that has `branch` checked out.
fn git_folder(path: &Path, branch: &str) {
  fs::create_dir_all(path).unwrap();
  fs::write(path.join("HEAD"), format!("ref: refs/heads/{branch}\n")).unwrap();
}

#[test]
fn a_subfolder_has_the_branch_of_its_repository() {
  let directory = tempfile::tempdir().unwrap();
  git_folder(&directory.path().join(".git"), "main");
  let folder = directory.path().join("app/src");
  fs::create_dir_all(&folder).unwrap();
  assert_eq!(ws_git::folder_branch(&folder).as_deref(), Some("main"));
}

#[test]
fn a_submodule_and_a_linked_worktree_follow_their_pointer() {
  let directory = tempfile::tempdir().unwrap();
  let root = directory.path();
  git_folder(&root.join(".git"), "main");
  git_folder(&root.join(".git/modules/dep"), "pinned");
  git_folder(&root.join(".git/worktrees/side"), "side");
  fs::create_dir_all(root.join("dep")).unwrap();
  fs::create_dir_all(root.join("side")).unwrap();
  // A submodule points relative to itself, a linked worktree with a whole path.
  fs::write(root.join("dep/.git"), "gitdir: ../.git/modules/dep\n").unwrap();
  fs::write(root.join("side/.git"), format!("gitdir: {}\n", root.join(".git/worktrees/side").display())).unwrap();
  assert_eq!(ws_git::folder_branch(&root.join("dep")).as_deref(), Some("pinned"));
  assert_eq!(ws_git::folder_branch(&root.join("side")).as_deref(), Some("side"));
}
