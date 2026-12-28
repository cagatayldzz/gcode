//! What a conversation's branch holds by itself, and sending it to a branch of `origin`.

use std::{fs, path::Path, process::Command};
use ws_git::{branch_changes, branch_file_diff, prepare_branch_commit, push_work};

/// Runs Git in `folder` and returns what it printed.
fn git(folder: &Path, arguments: &[&str]) -> String {
  let output = Command::new("git").arg("-C").arg(folder).args(arguments).output().unwrap();
  assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// A repository on `main` with a bare `origin`, and the work of `gc-1` committed beside it.
fn repository() -> (tempfile::TempDir, std::path::PathBuf) {
  let directory = tempfile::tempdir().unwrap();
  let (origin, root) = (directory.path().join("origin.git"), directory.path().join("project"));
  git(directory.path(), &["init", "--bare", "-b", "main", "origin.git"]);
  git(directory.path(), &["init", "-b", "main", "project"]);
  git(&root, &["config", "user.name", "Test"]);
  git(&root, &["config", "user.email", "test@example.com"]);
  git(&root, &["config", "commit.gpgsign", "false"]);
  fs::write(root.join("a.txt"), "one\n").unwrap();
  git(&root, &["add", "."]);
  git(&root, &["commit", "-m", "Start"]);
  git(&root, &["remote", "add", "origin", origin.to_str().unwrap()]);
  git(&root, &["push", "-u", "origin", "main"]);
  fs::write(root.join("a.txt"), "one\ntwo\n").unwrap();
  prepare_branch_commit(&root, "gc-1", &["a.txt".into()]).unwrap().publish(&root, "Add a line", "").unwrap();
  git(&root, &["checkout", "--", "a.txt"]);
  (directory, root)
}

#[test]
fn a_branch_lists_its_own_changes_while_the_folder_is_clean() {
  let (_directory, root) = repository();
  let changes = branch_changes(&root, "gc-1", "main").unwrap();
  assert_eq!(changes.len(), 1);
  assert_eq!((changes[0].change.path.as_path(), changes[0].added, changes[0].removed), (Path::new("a.txt"), 1, 0));
  assert!(branch_file_diff(&root, "gc-1", "main", Path::new("a.txt")).unwrap().contains("+two"));
}

#[test]
fn work_is_pushed_to_the_base_or_a_new_branch_without_moving_local_branches() {
  let (_directory, root) = repository();
  let before = git(&root, &["rev-parse", "main"]);
  push_work(&root, "gc-1", "main", "release", None).unwrap();
  push_work(&root, "gc-1", "main", "main", None).unwrap();
  assert_eq!(git(&root, &["show", "origin/main:a.txt"]), "one\ntwo");
  assert_eq!(git(&root, &["show", "origin/release:a.txt"]), "one\ntwo");
  assert_eq!(git(&root, &["rev-parse", "main"]), before);
}

#[test]
fn work_goes_on_top_of_a_target_that_moved_on() {
  let (_directory, root) = repository();
  fs::write(root.join("b.txt"), "other\n").unwrap();
  git(&root, &["add", "."]);
  git(&root, &["commit", "-m", "Other work"]);
  git(&root, &["push", "origin", "main"]);
  push_work(&root, "gc-1", "main", "main", None).unwrap();
  assert_eq!(git(&root, &["show", "origin/main:a.txt"]), "one\ntwo");
  assert_eq!(git(&root, &["show", "origin/main:b.txt"]), "other");
}

#[test]
fn work_reaches_several_branches_when_the_base_goes_last() {
  let (_directory, root) = repository();
  git(&root, &["push", "origin", "main:develop"]);
  for target in ["develop", "release", "main"] {
    push_work(&root, "gc-1", "main", target, None).unwrap();
  }
  for target in ["origin/develop:a.txt", "origin/release:a.txt", "origin/main:a.txt"] {
    assert_eq!(git(&root, &["show", target]), "one\ntwo");
  }
}
