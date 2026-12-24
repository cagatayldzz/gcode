//! Snapshots of the working tree, putting files back from them, and the cleanup of merged branches.

use std::{fs, path::Path, process::Command};

mod common;

/// Runs Git in `folder` and gives what it printed.
fn git(folder: &Path, args: &[&str]) -> String {
  let identity = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"];
  let output = Command::new("git").arg("-C").arg(folder).args(identity).args(args).output().unwrap();
  assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Changed, new and removed files go back; what was not asked for, the index and HEAD stay.
#[test]
fn only_the_named_files_go_back_to_the_checkpoint() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  git(&root, &["init"]);
  common::trust(&root);
  for name in ["kept", "edited", "removed", "other"] {
    fs::write(root.join(name), "committed\n").unwrap();
  }
  git(&root, &["add", "--all"]);
  git(&root, &["commit", "-m", "First"]);
  fs::write(root.join("edited"), "before the turn\n").unwrap();
  fs::write(root.join("untracked"), "before the turn\n").unwrap();
  let status = git(&root, &["status", "--porcelain"]);
  ws_git::take_checkpoint(&root, "refs/test/checkpoints/a/0").unwrap();
  // Taking it changes nothing the user sees.
  assert_eq!(git(&root, &["status", "--porcelain"]), status);
  assert_eq!(git(&root, &["log", "--format=%s", "--branches"]), "First");

  for name in ["edited", "untracked", "other", "added"] {
    fs::write(root.join(name), "after the turn\n").unwrap();
  }
  fs::remove_file(root.join("removed")).unwrap();
  let files: Vec<_> = ["edited", "untracked", "added", "removed", "kept"].iter().map(|name| folder.path().join(name)).collect();
  let changed = ws_git::restore_checkpoint(&root, "refs/test/checkpoints/a/0", &files).unwrap();
  assert_eq!(changed, files[..4]);
  assert_eq!(fs::read_to_string(root.join("edited")).unwrap(), "before the turn\n");
  assert_eq!(fs::read_to_string(root.join("untracked")).unwrap(), "before the turn\n");
  assert_eq!(fs::read_to_string(root.join("removed")).unwrap(), "committed\n");
  assert!(!root.join("added").exists());
  assert_eq!(fs::read_to_string(root.join("other")).unwrap(), "after the turn\n");

  ws_git::drop_checkpoints(&root, "refs/test/checkpoints/a/").unwrap();
  assert!(ws_git::restore_checkpoint(&root, "refs/test/checkpoints/a/0", &files).is_err());
}

/// A branch is removed once the base on the remote has its work, and not before.
#[test]
fn only_a_merged_branch_is_cleaned_up() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  git(&root, &["init", "--initial-branch=main"]);
  git(&root, &["commit", "--allow-empty", "-m", "First"]);
  git(&root, &["switch", "-c", "work-1"]);
  fs::write(root.join("file"), "work\n").unwrap();
  git(&root, &["add", "--all"]);
  git(&root, &["commit", "-m", "Work"]);
  git(&root, &["switch", "main"]);
  git(&root, &["update-ref", "refs/remotes/origin/main", "main"]);
  assert!(!ws_git::delete_merged_branch(&root, "work-1", "main").unwrap());
  git(&root, &["update-ref", "refs/remotes/origin/main", "work-1"]);
  assert!(ws_git::delete_merged_branch(&root, "work-1", "main").unwrap());
  assert!(!ws_git::has_branch(&root, "work-1"));
}
