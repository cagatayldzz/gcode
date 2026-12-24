//! Work of a branch leaves the folder that shows its base and comes back, without touching other edits.

mod common;

use std::{
  fs,
  path::{Path, PathBuf},
  process::Command,
};
use ws_git::{behind_origin, bring_work_back, fast_forward, prepare_branch_commit, set_work_aside, BehindBase, FolderWatch};

/// Runs `git` in the folder and fails the test when it does.
fn git(root: &Path, arguments: &[&str]) {
  assert!(Command::new("git").args(arguments).current_dir(root).status().unwrap().success());
}

/// Ten numbered lines, with some replaced.
fn lines(changed: &[(usize, &str)]) -> String {
  (1..=10).map(|line| changed.iter().find(|(at, _)| *at == line).map_or_else(|| format!("{line}\n"), |(_, text)| format!("{text}\n"))).collect()
}

/// A repository on `main` with one file, and a branch that holds a changed line of it and a new file, both still in the folder.
fn repository() -> tempfile::TempDir {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path();
  git(root, &["init", "-q", "--initial-branch=main"]);
  for (name, value) in [("user.name", "Test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false"), ("core.autocrlf", "false")] {
    git(root, &["config", name, value]);
  }
  fs::write(root.join("shared.txt"), lines(&[])).unwrap();
  git(root, &["add", "."]);
  git(root, &["commit", "-qm", "start"]);
  common::trust(root);
  fs::write(root.join("shared.txt"), lines(&[(2, "work")])).unwrap();
  fs::write(root.join("new.txt"), "work\n").unwrap();
  let commit = prepare_branch_commit(root, "gc-1", &["shared.txt".into(), "new.txt".into()]).unwrap();
  commit.publish(root, "Add the work", "").unwrap();
  folder
}

#[test]
fn work_leaves_the_folder_and_comes_back_beside_other_edits() {
  let folder = repository();
  let root = folder.path();
  fs::write(root.join("shared.txt"), lines(&[(2, "work"), (9, "other")])).unwrap();
  let mut watch = FolderWatch::begin(root).unwrap();

  let moved = set_work_aside(root, "gc-1", "main").unwrap();
  assert!(moved.kept.is_empty());
  assert_eq!(fs::read_to_string(root.join("shared.txt")).unwrap(), lines(&[(9, "other")]));
  assert!(!root.join("new.txt").exists());
  // The change the app made is nobody's.
  watch.forget(&moved.files).unwrap();
  assert!(watch.claim(None).unwrap().is_empty());

  assert!(bring_work_back(root, "gc-1", "main").unwrap().kept.is_empty());
  assert_eq!(fs::read_to_string(root.join("shared.txt")).unwrap(), lines(&[(2, "work"), (9, "other")]));
  assert_eq!(fs::read_to_string(root.join("new.txt")).unwrap(), "work\n");
}

#[test]
fn overlapping_and_staged_edits_stay_in_the_folder() {
  let folder = repository();
  let root = folder.path();
  fs::write(root.join("shared.txt"), lines(&[(2, "newer")])).unwrap();
  git(root, &["add", "new.txt"]);

  let moved = set_work_aside(root, "gc-1", "main").unwrap();
  assert_eq!(moved.files, Vec::<PathBuf>::new());
  assert_eq!(moved.kept.len(), 2);
  assert_eq!(fs::read_to_string(root.join("shared.txt")).unwrap(), lines(&[(2, "newer")]));
  assert!(root.join("new.txt").exists());
}

#[test]
fn a_folder_that_shows_another_branch_is_left_alone() {
  let folder = repository();
  let root = folder.path();
  git(root, &["switch", "-qc", "elsewhere"]);
  assert!(set_work_aside(root, "gc-1", "main").unwrap().files.is_empty());
  assert!(root.join("new.txt").exists());
}

/// The repository of the tests above after its branch was merged on the service and fetched, with the work taken out of the folder.
fn merged_on_the_service() -> tempfile::TempDir {
  let folder = repository();
  let root = folder.path();
  set_work_aside(root, "gc-1", "main").unwrap();
  // Stands for what a fetch reads after the service merged the branch.
  git(root, &["update-ref", "refs/remotes/origin/main", "gc-1"]);
  folder
}

/// The commit a name points to.
fn commit(root: &Path, name: &str) -> String {
  let output = Command::new("git").args(["rev-parse", name]).current_dir(root).output().unwrap();
  String::from_utf8(output.stdout).unwrap().trim().to_string()
}

#[test]
fn a_base_moves_forward_and_keeps_edits_that_combine_with_the_new_commits() {
  let folder = merged_on_the_service();
  let root = folder.path();
  fs::write(root.join("shared.txt"), lines(&[(9, "other")])).unwrap();
  fs::write(root.join("unrelated.txt"), "mine\n").unwrap();
  assert_eq!(behind_origin(root), Some(BehindBase { base: "main".into(), commits: 1 }));

  let moved = fast_forward(root, "main").unwrap();
  assert_eq!(moved.files.len(), 2);
  assert_eq!(commit(root, "main"), commit(root, "origin/main"));
  assert_eq!(fs::read_to_string(root.join("shared.txt")).unwrap(), lines(&[(2, "work"), (9, "other")]));
  assert_eq!(fs::read_to_string(root.join("new.txt")).unwrap(), "work\n");
  assert_eq!(fs::read_to_string(root.join("unrelated.txt")).unwrap(), "mine\n");
  assert_eq!(behind_origin(root), None);
}

#[test]
fn a_base_stays_where_edits_overlap_the_new_commits() {
  let folder = merged_on_the_service();
  let root = folder.path();
  let start = commit(root, "main");
  fs::write(root.join("shared.txt"), lines(&[(2, "newer")])).unwrap();

  let refused = fast_forward(root, "main").unwrap();
  assert_eq!(refused.kept, [PathBuf::from("shared.txt")]);
  assert_eq!(commit(root, "main"), start);
  assert_eq!(fs::read_to_string(root.join("shared.txt")).unwrap(), lines(&[(2, "newer")]));
  assert!(!root.join("new.txt").exists());
}

#[test]
fn a_base_stays_while_a_file_of_the_new_commits_is_staged() {
  let folder = merged_on_the_service();
  let root = folder.path();
  let start = commit(root, "main");
  fs::write(root.join("shared.txt"), lines(&[(9, "staged")])).unwrap();
  git(root, &["add", "shared.txt"]);

  assert_eq!(fast_forward(root, "main").unwrap().kept, [PathBuf::from("shared.txt")]);
  assert_eq!(commit(root, "main"), start);
  assert_eq!(fs::read_to_string(root.join("shared.txt")).unwrap(), lines(&[(9, "staged")]));
}

#[test]
fn other_staged_changes_and_branches_are_left_alone() {
  let folder = merged_on_the_service();
  let root = folder.path();
  let branch = commit(root, "gc-1");
  fs::write(root.join("staged.txt"), "mine\n").unwrap();
  git(root, &["add", "staged.txt"]);

  fast_forward(root, "main").unwrap();
  let output = Command::new("git").args(["diff", "--cached", "--name-only"]).current_dir(root).output().unwrap();
  assert_eq!(String::from_utf8_lossy(&output.stdout), "staged.txt\n");
  assert_eq!(commit(root, "gc-1"), branch);
}
