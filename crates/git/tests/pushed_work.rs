//! Whether finished work is on the default branch of `origin`.

use std::{fs, path::Path, process::Command};

use ws_git::pushed_work;

/// Runs `git` in `folder` and returns what it printed.
fn git(folder: &Path, args: &[&str]) -> String {
  let output = Command::new("git").arg("-C").arg(folder).args(args).output().unwrap();
  assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8(output.stdout).unwrap().trim_end().to_owned()
}

#[test]
fn work_counts_once_the_default_branch_of_origin_holds_it() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path();
  git(root, &["init", "--initial-branch=main"]);
  for (key, value) in [("user.name", "Test User"), ("user.email", "test@example.com"), ("commit.gpgsign", "false")] {
    git(root, &["config", key, value]);
  }
  let file = root.join("a.txt");
  fs::write(&file, "one\n").unwrap();
  git(root, &["add", "."]);
  git(root, &["commit", "-m", "First"]);
  let first = git(root, &["rev-parse", "HEAD"]);
  assert_eq!(pushed_work(root, None, &[], false), None, "there is no remote branch");
  // What a push leaves behind.
  git(root, &["update-ref", "refs/remotes/origin/main", &first]);
  assert_eq!(pushed_work(root, None, std::slice::from_ref(&file), false).as_deref(), Some(first.as_str()));

  fs::write(&file, "two\n").unwrap();
  assert_eq!(pushed_work(root, None, std::slice::from_ref(&file), false), None, "a change waits to be committed");
  git(root, &["commit", "-am", "Second"]);
  let second = git(root, &["rev-parse", "HEAD"]);
  assert_eq!(pushed_work(root, None, std::slice::from_ref(&file), false), None, "the commit waits to be pushed");
  assert_eq!(pushed_work(root, Some(&second), &[], true), None);
  assert_eq!(pushed_work(root, Some(&first), &[], true).as_deref(), Some(first.as_str()));
  git(root, &["update-ref", "refs/remotes/origin/main", &second]);
  assert_eq!(pushed_work(root, Some(&second), &[], true).as_deref(), Some(second.as_str()));
}
