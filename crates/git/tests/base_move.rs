//! The checked-out base moves forward to `origin` over uncommitted work, or changes nothing at all.

mod common;

use std::{
  fs,
  path::{Path, PathBuf},
  process::Command,
};
use ws_git::{fast_forward, prepare_base_resolution};

/// Runs `git` in the folder, fails the test when it does, and returns what it printed.
fn git(root: &Path, arguments: &[&str]) -> String {
  let output = Command::new("git").args(arguments).current_dir(root).output().unwrap();
  assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Ten numbered lines, with some replaced.
fn lines(changed: &[(usize, &str)]) -> String {
  (1..=10).map(|line| changed.iter().find(|(at, _)| *at == line).map_or_else(|| format!("{line}\n"), |(_, text)| format!("{text}\n"))).collect()
}

/// Writes a file of the folder, with the folders above it.
fn write(root: &Path, file: &str, text: &str) {
  let place = root.join(file);
  fs::create_dir_all(place.parent().unwrap()).unwrap();
  fs::write(place, text).unwrap();
}

/// The content of a file of the folder.
fn read(root: &Path, file: &str) -> String {
  fs::read_to_string(root.join(file)).unwrap()
}

/// A repository on `main` whose `origin/main` is one commit ahead: it changes line 2 of `shared.txt`, adds `new/file.txt` and
/// removes `old.txt`.
fn repository() -> tempfile::TempDir {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path();
  git(root, &["init", "-q", "--initial-branch=main"]);
  for (name, value) in [("user.name", "Test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false"), ("core.autocrlf", "false")] {
    git(root, &["config", name, value]);
  }
  write(root, "shared.txt", &lines(&[]));
  write(root, "old.txt", "old\n");
  write(root, "other.txt", "other\n");
  git(root, &["add", "."]);
  git(root, &["commit", "-qm", "start"]);
  git(root, &["branch", "beside"]);
  common::trust(root);
  write(root, "shared.txt", &lines(&[(2, "merged")]));
  write(root, "new/file.txt", "merged\n");
  git(root, &["rm", "-q", "old.txt"]);
  git(root, &["add", "."]);
  git(root, &["commit", "-qm", "merged"]);
  // Stands for what a fetch reads after the service merged a branch.
  git(root, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
  git(root, &["reset", "-q", "--hard", "HEAD~1"]);
  folder
}

/// Asserts that the base stayed where it was, and that the files in the way are exactly these.
fn assert_blocked(root: &Path, files: &[&str]) {
  let before = git(root, &["rev-parse", "main"]);
  let staged = git(root, &["diff", "--cached"]);
  let moved = fast_forward(root, "main").unwrap();
  assert_eq!(moved.kept, files.iter().map(PathBuf::from).collect::<Vec<_>>());
  assert!(moved.files.is_empty());
  assert_eq!(git(root, &["rev-parse", "main"]), before);
  assert_eq!(git(root, &["diff", "--cached"]), staged);
}

/// Asserts that the base reached `origin/main`, and that the other branch did not move.
fn assert_moved(root: &Path) {
  let beside = git(root, &["rev-parse", "beside"]);
  let moved = fast_forward(root, "main").unwrap();
  assert!(moved.kept.is_empty(), "{:?}", moved.kept);
  assert_eq!(moved.files.len(), 3);
  assert_eq!(git(root, &["rev-parse", "main"]), git(root, &["rev-parse", "origin/main"]));
  assert_eq!(git(root, &["rev-parse", "beside"]), beside);
}

#[test]
fn a_clean_folder_moves_forward() {
  let folder = repository();
  let root = folder.path();
  assert_moved(root);
  assert_eq!(read(root, "shared.txt"), lines(&[(2, "merged")]));
  assert_eq!(read(root, "new/file.txt"), "merged\n");
  assert!(!root.join("old.txt").exists());
  assert_eq!(git(root, &["status", "--porcelain"]), "");
}

#[test]
fn edits_that_do_not_overlap_survive_uncommitted_and_other_staged_changes_stay_staged() {
  let folder = repository();
  let root = folder.path();
  write(root, "shared.txt", &lines(&[(9, "mine")]));
  write(root, "other.txt", "staged\n");
  git(root, &["add", "other.txt"]);
  write(root, "untracked.txt", "mine\n");
  assert_moved(root);
  assert_eq!(read(root, "shared.txt"), lines(&[(2, "merged"), (9, "mine")]));
  assert_eq!(read(root, "new/file.txt"), "merged\n");
  assert!(!root.join("old.txt").exists());
  assert_eq!(git(root, &["diff", "--cached", "--name-only"]), "other.txt");
  assert_eq!(git(root, &["diff", "--name-only"]), "shared.txt");
  assert_eq!(read(root, "untracked.txt"), "mine\n");
}

#[test]
fn work_that_is_in_the_folder_as_it_arrives_becomes_committed() {
  let folder = repository();
  let root = folder.path();
  write(root, "shared.txt", &lines(&[(2, "merged"), (9, "mine")]));
  write(root, "new/file.txt", "merged\n");
  assert_moved(root);
  assert_eq!(read(root, "shared.txt"), lines(&[(2, "merged"), (9, "mine")]));
  assert_eq!(git(root, &["status", "--porcelain"]), "M shared.txt");
}

#[test]
fn overlapping_edits_are_named_and_nothing_changes_until_they_are_gone() {
  let folder = repository();
  let root = folder.path();
  write(root, "shared.txt", &lines(&[(2, "mine")]));
  write(root, "new/file.txt", "mine\n");
  write(root, "old.txt", "mine\n");
  assert_blocked(root, &["new/file.txt", "old.txt", "shared.txt"]);
  assert_eq!(read(root, "shared.txt"), lines(&[(2, "mine")]));
  assert_eq!(read(root, "new/file.txt"), "mine\n");
  assert_eq!(read(root, "old.txt"), "mine\n");
  // Offered again, it goes through.
  git(root, &["checkout", "--", "."]);
  fs::remove_dir_all(root.join("new")).unwrap();
  assert_moved(root);
}

#[test]
fn staged_changes_of_an_incoming_file_stop_the_move() {
  let folder = repository();
  let root = folder.path();
  write(root, "shared.txt", &lines(&[(9, "staged")]));
  git(root, &["add", "shared.txt"]);
  assert_blocked(root, &["shared.txt"]);
  assert_eq!(read(root, "shared.txt"), lines(&[(9, "staged")]));
}

#[test]
fn an_ignored_file_and_a_file_in_the_place_of_a_folder_are_not_replaced() {
  let folder = repository();
  let root = folder.path();
  write(root, ".git/info/exclude", "new\n");
  write(root, "new", "mine\n");
  assert_blocked(root, &["new/file.txt"]);
  // The same with a change that sends the move the longer way.
  write(root, "shared.txt", &lines(&[(9, "mine")]));
  assert_blocked(root, &["new/file.txt"]);
  assert_eq!(read(root, "new"), "mine\n");
}

#[test]
fn a_base_with_commits_of_its_own_is_left_alone() {
  let folder = repository();
  let root = folder.path();
  write(root, "other.txt", "local\n");
  git(root, &["commit", "-qam", "local"]);
  assert!(fast_forward(root, "main").unwrap_err().contains("commits of their own"));
  // Ahead only is nothing to move.
  git(root, &["update-ref", "refs/remotes/origin/main", "HEAD~1"]);
  assert!(fast_forward(root, "main").unwrap().files.is_empty());
}

#[test]
fn a_folder_that_shows_another_branch_is_left_alone() {
  let folder = repository();
  let root = folder.path();
  git(root, &["switch", "-q", "beside"]);
  let before = git(root, &["rev-parse", "main"]);
  assert!(fast_forward(root, "main").unwrap().files.is_empty());
  assert_eq!(git(root, &["rev-parse", "main"]), before);
}

#[test]
fn overlapping_edits_are_combined_in_copies_and_the_base_moves_with_them() {
  let folder = repository();
  let root = folder.path();
  write(root, "shared.txt", &lines(&[(2, "mine")]));
  let resolution = prepare_base_resolution(root, "main").unwrap().unwrap();
  assert_eq!(resolution.marked, [PathBuf::from("shared.txt")]);
  let copy = resolution.folder.join("shared.txt").display().to_string();
  assert!(read(root, &copy).contains("<<<<<<< uncommitted"));
  // The project's file is untouched, and markers that are left keep the base where it is.
  assert_eq!(read(root, "shared.txt"), lines(&[(2, "mine")]));
  let before = git(root, &["rev-parse", "main"]);
  assert!(resolution.publish(root).unwrap_err().contains("not resolved"));
  assert_eq!(git(root, &["rev-parse", "main"]), before);

  write(root, &copy, &lines(&[(2, "merged and mine")]));
  // A file edited after it was handed out is not replaced.
  write(root, "shared.txt", &lines(&[(2, "newer")]));
  assert_eq!(resolution.publish(root).unwrap().kept, [PathBuf::from("shared.txt")]);
  assert_eq!(read(root, "shared.txt"), lines(&[(2, "newer")]));

  write(root, "shared.txt", &lines(&[(2, "mine")]));
  assert!(resolution.publish(root).unwrap().kept.is_empty());
  assert_eq!(git(root, &["rev-parse", "main"]), git(root, &["rev-parse", "origin/main"]));
  assert_eq!(read(root, "shared.txt"), lines(&[(2, "merged and mine")]));
  assert_eq!(git(root, &["diff", "--name-only"]), "shared.txt");
  assert_eq!(git(root, &["diff", "--cached"]), "");
  assert!(!root.join(".merge-conflicts").exists());
}
