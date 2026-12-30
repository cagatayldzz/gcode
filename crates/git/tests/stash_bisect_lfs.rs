//! Checks the stash list, its safety when applying conflicts, a guided bisect and reading LFS output, in disposable repositories.

use std::{fs, path::Path, process::Command};
use ws_git::{
  apply_stash, bisect_found, bisect_mark, bisect_reset, bisect_start, bisect_state, drop_stash, lfs_track, parse_lfs_files, parse_lfs_patterns,
  stash_patch, stashes, with_cancel, CancelToken, Mark, CANCELLED,
};

/// Run Git in the disposable repository and fail the test when it fails.
fn git(path: &Path, arguments: &[&str]) -> String {
  let output = Command::new("git").arg("-C").arg(path).args(arguments).output().unwrap();
  assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// A repository with one committed file.
fn repository() -> tempfile::TempDir {
  let dir = tempfile::tempdir().unwrap();
  git(dir.path(), &["init", "--initial-branch=main"]);
  for (key, value) in [("user.name", "Ada"), ("user.email", "ada@example.com"), ("commit.gpgsign", "false"), ("core.hooksPath", "/dev/null")] {
    git(dir.path(), &["config", key, value]);
  }
  commit(dir.path(), "a.txt", "one\n", "first");
  dir
}

/// Write a file and commit it.
fn commit(path: &Path, file: &str, text: &str, message: &str) {
  fs::write(path.join(file), text).unwrap();
  git(path, &["add", file]);
  git(path, &["commit", "-m", message]);
}

#[test]
fn a_stash_can_be_read_applied_and_dropped_without_losing_it_on_a_conflict() {
  let dir = repository();
  let path = dir.path();
  fs::write(path.join("a.txt"), "stashed\n").unwrap();
  fs::write(path.join("new.txt"), "untracked\n").unwrap();
  git(path, &["stash", "push", "--include-untracked", "-m", "work"]);
  let found = stashes(path).unwrap();
  assert_eq!((found.len(), found[0].selector.as_str()), (1, "stash@{0}"));
  assert!(found[0].subject.contains("work"));
  let patch = stash_patch(path, &found[0].id).unwrap();
  assert!(patch.contains("+stashed") && patch.contains("new.txt"), "{patch}");

  // A later commit to the same line makes applying conflict; the entry stays.
  commit(path, "a.txt", "other\n", "second");
  assert!(apply_stash(path, &found[0].id).unwrap_err().contains("stash is kept"));
  assert_eq!(stashes(path).unwrap().len(), 1);
  assert!(fs::read_to_string(path.join("a.txt")).unwrap().contains("<<<<<<<"));

  git(path, &["reset", "--hard"]);
  git(path, &["clean", "-fd"]);
  git(path, &["revert", "--no-edit", "HEAD"]);
  apply_stash(path, &found[0].id).unwrap();
  assert_eq!(fs::read_to_string(path.join("a.txt")).unwrap(), "stashed\n");
  assert_eq!(stashes(path).unwrap().len(), 1, "applying keeps the entry");
  drop_stash(path, &found[0].id).unwrap();
  assert!(stashes(path).unwrap().is_empty());
  assert!(drop_stash(path, &found[0].id).unwrap_err().contains("no longer there"));
}

#[test]
fn a_bisect_finds_the_first_bad_commit_and_goes_back() {
  let dir = repository();
  let path = dir.path();
  let good = git(path, &["rev-parse", "HEAD"]);
  for number in 2..=8 {
    let text = if number >= 6 { format!("{number} broken\n") } else { format!("{number}\n") };
    commit(path, "a.txt", &text, &format!("commit {number}"));
  }
  assert_eq!(bisect_state(path).unwrap(), None);
  assert!(bisect_start(path, "HEAD", "--all").unwrap_err().contains("no commit named"));
  fs::write(path.join("a.txt"), "uncommitted\n").unwrap();
  assert!(bisect_start(path, "HEAD", &good).unwrap_err().contains("stash your changes"));
  git(path, &["checkout", "--", "a.txt"]);

  let mut step = bisect_start(path, "HEAD", &good).unwrap();
  for _ in 0..8 {
    if bisect_found(path).is_some() {
      break;
    }
    let broken = fs::read_to_string(path.join("a.txt")).unwrap().contains("broken");
    step = bisect_mark(path, if broken { Mark::Bad } else { Mark::Good }).unwrap();
  }
  assert!(step.message.contains("commit 6"), "{}", step.message);
  assert!(bisect_found(path).unwrap().ends_with("] commit 6"));
  bisect_reset(path).unwrap();
  assert_eq!(bisect_state(path).unwrap(), None);
  assert_eq!(git(path, &["branch", "--show-current"]), "main");
  assert!(bisect_mark(path, Mark::Good).unwrap_err().contains("No bisect"));
}

/// The finding is read from the log as Git writes it before and since 2.56; a commit that only might be it is not a finding.
#[test]
fn a_bisect_finding_is_read_in_both_spellings() {
  let dir = repository();
  let path = dir.path();
  for (line, found) in [
    ("# first bad commit: [abc] broke it", Some("[abc] broke it")),
    ("# first 'bad' commit: [abc] broke it", Some("[abc] broke it")),
    ("# possible first 'bad' commit: [abc] broke it", None),
  ] {
    fs::write(path.join(".git/BISECT_LOG"), format!("git bisect start\n{line}\n")).unwrap();
    assert_eq!(bisect_found(path).as_deref(), found, "{line}");
  }
}

#[test]
fn a_cancelled_operation_changes_nothing() {
  let dir = repository();
  let path = dir.path();
  let token = CancelToken::default();
  token.cancel();
  let error = with_cancel(&token, || ws_git::fetch(path, None, |_| {})).unwrap_err();
  assert_eq!(error, CANCELLED);
  assert!(ws_git::quick_status(path).is_some_and(|(changed, _)| changed == 0));
}

#[test]
fn lfs_listings_and_attributes_are_read() {
  let files = parse_lfs_files("4d7a214614 * art/big one.psd\n9a1b2c3d4e - video.mp4\nnoise\n");
  assert_eq!(files.len(), 2);
  assert_eq!((files[0].path.as_str(), files[0].downloaded, files[1].downloaded), ("art/big one.psd", true, false));
  let patterns = parse_lfs_patterns("# comment filter=lfs\n*.psd filter=lfs diff=lfs merge=lfs -text\n*.txt text\n");
  assert_eq!(patterns, ["*.psd"]);
  assert!(lfs_track(repository().path(), "  ").unwrap_err().contains("pattern"));
}
