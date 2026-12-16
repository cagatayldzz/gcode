//! Checks patch export, preview and apply, permalink sources, and binary, renamed and overlapping conflicts, in temporary
//! repositories.

use std::{fs, path::Path, process::Command};
use ws_git::{apply_patch, changes_patch, commit_patch, conflict_versions, permalink_source, preview_patch, unresolved_conflicts, ConflictKind};

/// Run Git in the disposable repository; the caller says whether it has to succeed.
fn git_status(path: &Path, arguments: &[&str]) -> bool {
  Command::new("git").arg("-C").arg(path).args(arguments).output().unwrap().status.success()
}

/// Run Git and fail the test when it fails.
fn git(path: &Path, arguments: &[&str]) {
  assert!(git_status(path, arguments), "git {arguments:?}");
}

/// A repository with its own identity.
fn repository() -> tempfile::TempDir {
  let dir = tempfile::tempdir().unwrap();
  git(dir.path(), &["init", "--initial-branch=main"]);
  for (key, value) in [("user.name", "Ada"), ("user.email", "ada@example.com"), ("commit.gpgsign", "false"), ("core.hooksPath", "/dev/null")] {
    git(dir.path(), &["config", key, value]);
  }
  dir
}

/// Write a file and commit everything.
fn commit(path: &Path, file: &str, bytes: &[u8]) {
  fs::write(path.join(file), bytes).unwrap();
  git(path, &["add", "-A"]);
  git(path, &["commit", "-m", file]);
}

#[test]
fn changes_and_commits_become_patches_that_are_previewed_before_they_apply() {
  let dir = repository();
  let path = dir.path();
  commit(path, "a.txt", b"one\ntwo\n");
  assert!(changes_patch(path).unwrap_err().contains("no changes"));
  fs::write(path.join("a.txt"), "one\nTWO\nthree\n").unwrap();
  let outside = tempfile::tempdir().unwrap();
  let file = outside.path().join("change.patch");
  fs::write(&file, changes_patch(path).unwrap()).unwrap();
  git(path, &["checkout", "--", "a.txt"]);
  let preview = preview_patch(path, &file).unwrap();
  assert_eq!(preview.problem, None);
  assert_eq!((preview.files[0].path.as_str(), preview.files[0].added, preview.files[0].removed), ("a.txt", 2, 1));
  assert_eq!(fs::read_to_string(path.join("a.txt")).unwrap(), "one\ntwo\n", "the preview changes nothing");
  apply_patch(path, &file, &preview.text).unwrap();
  assert_eq!(fs::read_to_string(path.join("a.txt")).unwrap(), "one\nTWO\nthree\n");
  assert!(preview_patch(path, &file).unwrap().problem.is_some(), "it no longer fits");
  assert!(apply_patch(path, &file, "something else").unwrap_err().contains("changed since"));
  fs::write(&file, "not a patch\n").unwrap();
  assert!(preview_patch(path, &file).is_err());

  commit(path, "a.txt", b"one\nTWO\nthree\n");
  let head = git2::Repository::open(path).unwrap().head().unwrap().target().unwrap().to_string();
  let exported = String::from_utf8(commit_patch(path, &head).unwrap()).unwrap();
  assert!(exported.starts_with("From ") && exported.contains("Subject: [PATCH] a.txt"), "{exported}");

  let source = permalink_source(&path.join("a.txt")).unwrap();
  assert_eq!((source.commit, source.file.as_str()), (head, "a.txt"));
  assert!(source.warning.unwrap().contains("not pushed"));
  fs::write(path.join("new.txt"), "new\n").unwrap();
  assert!(permalink_source(&path.join("new.txt")).unwrap_err().contains("Commit the file"));
}

#[test]
fn binary_renamed_and_overlapping_conflicts_are_told_apart() {
  let dir = repository();
  let path = dir.path();
  let lines = |first: &str, last: &str| format!("{first}\nb\nc\nd\ne\nf\ng\nh\n{last}\n");
  fs::write(path.join("image.bin"), [0u8, 1, 2]).unwrap();
  fs::write(path.join("old.txt"), "shared\nbody\nof\nthe\nrenamed\nfile\n").unwrap();
  commit(path, "text.txt", lines("a", "i").as_bytes());
  git(path, &["checkout", "-b", "other"]);
  fs::write(path.join("image.bin"), [0u8, 9, 9]).unwrap();
  fs::write(path.join("old.txt"), "shared\nbody\nof\nthe\nrenamed\nfile, theirs\n").unwrap();
  commit(path, "text.txt", lines("theirs top", "theirs end").as_bytes());
  git(path, &["checkout", "main"]);
  fs::write(path.join("image.bin"), [0u8, 5, 5]).unwrap();
  git(path, &["mv", "old.txt", "new.txt"]);
  fs::write(path.join("new.txt"), "shared\nbody\nof\nthe\nrenamed\nfile, ours\n").unwrap();
  commit(path, "text.txt", lines("ours top", "ours end").as_bytes());
  assert!(!git_status(path, &["merge", "other"]));

  let binary = conflict_versions(path, "image.bin").unwrap();
  assert!(binary.binary && binary.base.is_none() && binary.ours.is_none());
  let renamed = conflict_versions(path, "new.txt").unwrap();
  assert_eq!(renamed.kind, ConflictKind::BothModified);
  assert!(renamed.base.unwrap().ends_with("file\n") && renamed.theirs.unwrap().ends_with("theirs\n"));
  let text = conflict_versions(path, "text.txt").unwrap();
  assert_eq!(text.ours.unwrap(), lines("ours top", "ours end"));
  let mut result = fs::read_to_string(path.join("text.txt")).unwrap();
  assert_eq!(unresolved_conflicts(&result), 2);
  result = result.replacen("<<<<<<<", "", 1);
  assert!(unresolved_conflicts(&result) >= 1);
}
