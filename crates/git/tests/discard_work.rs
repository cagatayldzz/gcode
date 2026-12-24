//! The work of one conversation is taken back without touching the edits of others, committed or not.

mod common;

use std::{fs, path::Path, path::PathBuf, process::Command};
use ws_git::{discard_work, has_branch, plan_discard, prepare_work_commit, FolderWatch, Part, ThreadWork};

/// Runs `git` in the folder and fails the test when it does.
fn git(root: &Path, arguments: &[&str]) {
  assert!(Command::new("git").args(arguments).current_dir(root).status().unwrap().success());
}

/// Ten numbered lines, with some replaced.
fn lines(changed: &[(usize, &str)]) -> String {
  (1..=10).map(|line| changed.iter().find(|(at, _)| *at == line).map_or_else(|| format!("{line}\n"), |(_, text)| format!("{text}\n"))).collect()
}

/// A repository on `main` with one committed file.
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
  folder
}

/// Makes a change in the folder and returns it as the part of one conversation.
fn change(watch: &mut FolderWatch, root: &Path, file: &str, text: &str) -> Vec<Part> {
  fs::write(root.join(file), text).unwrap();
  watch.claim(None).unwrap()
}

/// Commits the parts to a branch that is not checked out.
fn commit(root: &Path, branch: &str, parts: &[Part]) {
  prepare_work_commit(root, branch, parts, &[]).unwrap().commit.unwrap().publish(root, "Add the work", "").unwrap();
}

#[test]
fn only_the_own_lines_and_files_leave_the_folder_and_the_branch_is_deleted() {
  let folder = repository();
  let root = folder.path();
  let mut watch = FolderWatch::begin(root).unwrap();
  // Committed work of the thread, then another thread's line in the same file, then more uncommitted work of the thread.
  let mut first = change(&mut watch, root, "shared.txt", &lines(&[(2, "mine")]));
  first.extend(change(&mut watch, root, "new.txt", "mine\n"));
  commit(root, "gc-1", &first);
  let other = change(&mut watch, root, "shared.txt", &lines(&[(2, "mine"), (9, "other")]));
  let second = change(&mut watch, root, "shared.txt", &lines(&[(2, "mine"), (5, "more"), (9, "other")]));
  fs::write(root.join("own.txt"), "the user's\n").unwrap();

  let work = ThreadWork { branch: Some(("gc-1".into(), "main".into())), parts: second, others: other, ..Default::default() };
  let plan = plan_discard(root, &work).unwrap();
  assert_eq!(plan.files, [PathBuf::from("new.txt"), PathBuf::from("shared.txt")]);
  assert_eq!((plan.commits.len(), plan.deleted_branch.as_deref()), (1, Some("gc-1")));
  assert!(has_branch(root, "gc-1"), "a plan changes nothing");

  let done = discard_work(root, &work, "thread").unwrap();
  assert_eq!(done.failure, None);
  assert_eq!(fs::read_to_string(root.join("shared.txt")).unwrap(), lines(&[(9, "other")]));
  assert!(!root.join("new.txt").exists());
  assert_eq!(fs::read_to_string(root.join("own.txt")).unwrap(), "the user's\n");
  assert!(!has_branch(root, "gc-1"));

  // The commands of the result bring everything back.
  for command in done.restore.unwrap().lines() {
    let arguments: Vec<String> = command.split_whitespace().skip(1).map(|word| word.trim_matches('\'').to_string()).collect();
    git(root, &arguments.iter().map(String::as_str).collect::<Vec<_>>());
  }
  assert!(has_branch(root, "gc-1"));
  assert_eq!(fs::read_to_string(root.join("new.txt")).unwrap(), "mine\n");
  assert_eq!(fs::read_to_string(root.join("shared.txt")).unwrap(), lines(&[(2, "mine"), (5, "more"), (9, "other")]));
}

#[test]
fn a_file_whose_changes_cannot_be_told_apart_is_left_and_named() {
  let folder = repository();
  let root = folder.path();
  let mut watch = FolderWatch::begin(root).unwrap();
  let parts = change(&mut watch, root, "shared.txt", &lines(&[(2, "mine")]));
  // The user edits the same line afterwards.
  fs::write(root.join("shared.txt"), lines(&[(2, "newer")])).unwrap();
  // Changes nobody kept track of stay as well.
  fs::write(root.join("old.txt"), "unknown\n").unwrap();

  let work = ThreadWork { parts, unclear: vec!["old.txt".into()], ..Default::default() };
  let done = discard_work(root, &work, "thread").unwrap();
  assert_eq!(done.done.kept, [PathBuf::from("old.txt"), PathBuf::from("shared.txt")]);
  assert!(done.done.files.is_empty());
  assert_eq!(fs::read_to_string(root.join("shared.txt")).unwrap(), lines(&[(2, "newer")]));
  assert!(root.join("old.txt").exists());
}

#[test]
fn work_of_another_thread_that_was_committed_along_is_not_removed() {
  let folder = repository();
  let root = folder.path();
  let mut watch = FolderWatch::begin(root).unwrap();
  change(&mut watch, root, "shared.txt", &lines(&[(2, "mine")]));
  let other = change(&mut watch, root, "shared.txt", &lines(&[(2, "mine"), (9, "other")]));
  // The whole file, with the other's line, went to the branch.
  ws_git::prepare_branch_commit(root, "gc-1", &["shared.txt".into()]).unwrap().publish(root, "Add the work", "").unwrap();

  let work = ThreadWork { branch: Some(("gc-1".into(), "main".into())), others: other, ..Default::default() };
  let done = discard_work(root, &work, "thread").unwrap();
  assert_eq!(done.done.kept, [PathBuf::from("shared.txt")]);
  assert_eq!(fs::read_to_string(root.join("shared.txt")).unwrap(), lines(&[(2, "mine"), (9, "other")]));
}

#[test]
fn a_checked_out_branch_keeps_its_commits() {
  let folder = repository();
  let root = folder.path();
  let mut watch = FolderWatch::begin(root).unwrap();
  let parts = change(&mut watch, root, "shared.txt", &lines(&[(2, "mine")]));

  let work = ThreadWork { branch: Some(("main".into(), "main".into())), parts, ..Default::default() };
  let done = discard_work(root, &work, "thread").unwrap();
  assert!(done.done.deleted_branch.is_none() && done.done.staying.is_some());
  assert!(has_branch(root, "main"));
  assert_eq!(fs::read_to_string(root.join("shared.txt")).unwrap(), lines(&[]));
}
