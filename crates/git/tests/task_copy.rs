//! The separate checkout a delegated task works in.

use std::{fs, path::Path, process::Command};

mod common;

/// Runs Git in `folder` and expects it to succeed.
fn git(folder: &Path, args: &[&str]) {
  let identity = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"];
  let output = Command::new("git").arg("-C").arg(folder).args(identity).args(args).output().unwrap();
  assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
}

/// The copy starts with the uncommitted files of the checkpoint, and what is written there stays there.
#[test]
fn a_copy_holds_the_checkpoint_and_keeps_its_writes_to_itself() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().join("main");
  fs::create_dir(&root).unwrap();
  git(&root, &["init"]);
  common::trust(&root);
  git(&root, &["commit", "--allow-empty", "-m", "First"]);
  fs::write(root.join("notes"), "uncommitted\n").unwrap();
  ws_git::take_checkpoint(&root, "refs/test/checkpoints/a/0").unwrap();
  let copy = folder.path().join("copy");
  ws_git::add_copy(&root, &copy, "refs/test/checkpoints/a/0").unwrap();
  assert_eq!(fs::read_to_string(copy.join("notes")).unwrap(), "uncommitted\n");
  fs::write(copy.join("notes"), "changed by the task\n").unwrap();
  assert_eq!(fs::read_to_string(root.join("notes")).unwrap(), "uncommitted\n");
  // Work in it is not thrown away.
  assert!(ws_git::remove_copy(&root, &copy).is_err());
  fs::write(copy.join("notes"), "uncommitted\n").unwrap();
  ws_git::remove_copy(&root, &copy).unwrap();
  assert!(!copy.exists());
}
