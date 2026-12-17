//! Checks that a permalink for lines chosen in an editor buffer is compared with the committed file, not only with the disk.

use std::{fs, path::Path, process::Command};
use ws_git::{permalink_source, permalink_source_for_selection, Selection};

/// Runs Git in the disposable repository and fails the test when it fails.
fn git(path: &Path, arguments: &[&str]) {
  assert!(Command::new("git").arg("-C").arg(path).args(arguments).output().unwrap().status.success(), "git {arguments:?}");
}

/// A pushed repository (the remote branch reaches HEAD) whose `a.txt` holds the lines one to five.
fn pushed_repository() -> tempfile::TempDir {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path();
  git(path, &["init", "--initial-branch=main"]);
  for (key, value) in [("user.name", "Ada"), ("user.email", "ada@example.com"), ("commit.gpgsign", "false"), ("core.hooksPath", "/dev/null")] {
    git(path, &["config", key, value]);
  }
  fs::write(path.join("a.txt"), "one\ntwo\nthree\nfour\nfive\n").unwrap();
  git(path, &["add", "-A"]);
  git(path, &["commit", "-m", "first"]);
  git(path, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
  dir
}

/// The link source for lines `first..=last` of `buffer`.
fn source(dir: &tempfile::TempDir, buffer: &str, first: u32, last: u32) -> Option<String> {
  permalink_source_for_selection(&dir.path().join("a.txt"), Selection { text: buffer, first, last }).unwrap().warning
}

#[test]
fn a_clean_buffer_gives_an_exact_link_without_a_warning() {
  let dir = pushed_repository();
  assert_eq!(source(&dir, "one\ntwo\nthree\nfour\nfive\n", 2, 3), None);
  assert_eq!(permalink_source(&dir.path().join("a.txt")).unwrap().warning, None);
}

#[test]
fn unsaved_lines_above_the_selection_are_reported_although_the_disk_is_clean() {
  let dir = pushed_repository();
  // The disk still equals the commit, so the old check saw nothing wrong; the buffer shifted the selection by two lines.
  assert_eq!(permalink_source(&dir.path().join("a.txt")).unwrap().warning, None);
  let warning = source(&dir, "new 1\nnew 2\none\ntwo\nthree\nfour\nfive\n", 4, 5).unwrap();
  assert!(warning.contains("unsaved or local changes"), "{warning}");
}

#[test]
fn unsaved_deletions_and_edits_inside_the_selection_are_reported() {
  let dir = pushed_repository();
  assert!(source(&dir, "one\nthree\nfour\nfive\n", 2, 3).is_some(), "a deleted line moves the text");
  assert!(source(&dir, "one\ntwo changed\nthree\nfour\nfive\n", 2, 2).is_some(), "an edit inside the lines");
  assert!(source(&dir, "one\ntwo\nthree\n", 4, 5).is_some(), "lines the buffer no longer has");
}

#[test]
fn an_edit_that_leaves_the_selected_lines_in_place_does_not_warn() {
  let dir = pushed_repository();
  // The change is below the selection and the line numbers above it are untouched; the link is exact for those lines.
  assert_eq!(source(&dir, "one\ntwo\nthree\nfour\nfive\nsix\n", 2, 3), None);
  // Line endings of the buffer do not matter.
  assert_eq!(source(&dir, "one\r\ntwo\r\nthree\r\nfour\r\nfive\r\n", 2, 3), None);
}

#[test]
fn an_unpushed_commit_and_changed_lines_are_both_told() {
  let dir = pushed_repository();
  git(dir.path(), &["update-ref", "-d", "refs/remotes/origin/main"]);
  let warning = source(&dir, "x\none\ntwo\nthree\nfour\nfive\n", 3, 3).unwrap();
  assert!(warning.contains("not pushed") && warning.contains("unsaved or local changes"), "{warning}");
}
