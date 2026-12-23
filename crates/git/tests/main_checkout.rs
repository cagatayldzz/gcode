//! Which repository a linked worktree belongs to, which decides whether it is trusted with it.

use std::{fs, path::Path, process::Command};

/// Runs Git in `folder` and expects it to succeed.
fn git(folder: &Path, args: &[&str]) {
  let identity = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"];
  let output = Command::new("git").arg("-C").arg(folder).args(identity).args(args).output().unwrap();
  assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn a_linked_worktree_names_its_repository_and_a_copied_link_does_not() {
  let folder = tempfile::tempdir().unwrap();
  let main = folder.path().join("main");
  fs::create_dir(&main).unwrap();
  git(&main, &["init"]);
  git(&main, &["commit", "--allow-empty", "-m", "First"]);
  let linked = folder.path().join("linked");
  git(&main, &["worktree", "add", linked.to_str().unwrap()]);
  assert_eq!(ws_git::main_checkout(&linked), Some(main.canonicalize().unwrap()));
  assert_eq!(ws_git::main_checkout(&main), None);
  // A folder that only copies the link of a worktree is not one: the repository records another folder.
  let impostor = folder.path().join("impostor");
  fs::create_dir(&impostor).unwrap();
  fs::copy(linked.join(".git"), impostor.join(".git")).unwrap();
  assert_eq!(ws_git::main_checkout(&impostor), None);
}
