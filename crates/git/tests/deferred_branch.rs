//! Verifies that a worktree without a branch gets one only once something in it changes.

use std::{fs, path::Path, process::Command};

/// Runs Git in `path` and returns what it printed.
fn git(path: &Path, args: &[&str]) -> String {
  let output = Command::new("git").arg("-C").arg(path).args(args).output().unwrap();
  assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// An untouched worktree stays without a branch; a changed one keeps its changes on a new branch, numbered if the name is taken.
#[test]
fn the_branch_is_made_with_the_first_change() {
  let temp = tempfile::tempdir().unwrap();
  let source = temp.path().join("source");
  fs::create_dir(&source).unwrap();
  git(&source, &["init", "--initial-branch=main"]);
  git(&source, &["config", "user.email", "test@example.com"]);
  git(&source, &["config", "user.name", "Test"]);
  git(&source, &["config", "commit.gpgsign", "false"]);
  git(&source, &["commit", "--allow-empty", "-m", "base"]);
  git(&source, &["branch", "work-1"]);
  let base = ws_git::head_commit_id(&source).unwrap();
  let tree = ws_git::add_detached_worktree(&source, &temp.path().join("work"), &base).unwrap();
  // What a setup command wrote belongs to the baseline.
  fs::write(tree.join("setup.txt"), "setup\n").unwrap();
  let baseline = ws_git::local_changes(&tree).unwrap();

  assert!(!ws_git::branch_changes(&tree, "work-1", &base, &baseline, false).unwrap());
  assert_eq!(git(&tree, &["branch", "--show-current"]), "");

  fs::write(tree.join("code.txt"), "changed\n").unwrap();
  assert!(ws_git::branch_changes(&tree, "work-1", &base, &baseline, false).unwrap());
  assert_eq!(git(&tree, &["branch", "--show-current"]), "work-1-2");
  assert_eq!(fs::read_to_string(tree.join("code.txt")).unwrap(), "changed\n");
  assert_eq!(git(&source, &["branch", "--show-current"]), "main");
}
