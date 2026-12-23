//! Conflicts between a work branch and its base are handed out, combined and committed to the branch, without losing either side.

mod common;

use std::{
  fs,
  path::{Path, PathBuf},
  process::Command,
};
use ws_git::{merge_work_branch, prepare_branch_commit, prepare_resolution, review_branch};

/// Runs Git in the repository and returns what it printed.
fn git(path: &Path, args: &[&str]) -> String {
  let output = Command::new("git").arg("-C").arg(path).args(args).output().unwrap();
  assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8(output.stdout).unwrap().trim_end().into()
}

/// A repository whose branch `gc-1` and `main` both changed `both.txt`, while `main` removed `removed.txt`, which the branch changed.
/// The folder shows `main`, without uncommitted changes.
fn conflicting() -> tempfile::TempDir {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path();
  git(root, &["init", "--initial-branch=main"]);
  for (key, value) in [("user.name", "Test User"), ("user.email", "test@example.com"), ("commit.gpgsign", "false")] {
    git(root, &["config", key, value]);
  }
  fs::write(root.join("both.txt"), "first\nmiddle\nlast\n").unwrap();
  fs::write(root.join("removed.txt"), "one\n").unwrap();
  git(root, &["add", "."]);
  git(root, &["commit", "-m", "Initial commit"]);
  common::trust(root);
  fs::write(root.join("both.txt"), "first\nfrom the branch\nlast\n").unwrap();
  fs::write(root.join("removed.txt"), "two\n").unwrap();
  let files: Vec<PathBuf> = ["both.txt", "removed.txt"].map(PathBuf::from).into();
  prepare_branch_commit(root, "gc-1", &files).unwrap().publish(root, "feat: work", "").unwrap();
  fs::write(root.join("both.txt"), "first\nfrom main\nlast\n").unwrap();
  fs::remove_file(root.join("removed.txt")).unwrap();
  git(root, &["add", "--all"]);
  git(root, &["commit", "-m", "Main moves on"]);
  dir
}

/// The files are written out beside the project without a change to it, and the combined ones make the branch mergeable.
#[test]
fn combined_files_make_the_branch_mergeable() {
  let dir = conflicting();
  let root = dir.path();
  let main = git(root, &["rev-parse", "main"]);
  let resolution = prepare_resolution(root, "gc-1", "main").unwrap().expect("the branches conflict");
  assert_eq!((&resolution.marked, &resolution.kept), (&vec![PathBuf::from("both.txt")], &vec![PathBuf::from("removed.txt")]));
  assert_eq!(git(root, &["status", "--porcelain"]), "", "the files to combine are no change of the project");
  let file = root.join(&resolution.folder).join("both.txt");
  let text = fs::read_to_string(&file).unwrap();
  for part in ["from the branch", "from main", "middle", "<<<<<<< gc-1", ">>>>>>> main"] {
    assert!(text.contains(part), "{part} is missing in {text}");
  }

  fs::write(&file, "first\nfrom the branch\nfrom main\nlast\n").unwrap();
  assert_eq!(resolution.publish(root).unwrap(), None);
  assert_eq!(git(root, &["rev-parse", "main"]), main, "the base waits for the user");
  assert_eq!(git(root, &["show", "gc-1:both.txt"]), "first\nfrom the branch\nfrom main\nlast");
  assert_eq!(git(root, &["show", "gc-1:removed.txt"]), "two", "a file that one side changed is not removed");
  assert_eq!(git(root, &["status", "--porcelain"]), "");
  assert!(!root.join(".merge-conflicts").exists());

  assert!(review_branch(root, "gc-1", "main").unwrap().conflicts.is_empty());
  merge_work_branch(root, "gc-1", "main").unwrap();
  assert_eq!(fs::read_to_string(root.join("both.txt")).unwrap(), "first\nfrom the branch\nfrom main\nlast\n");
  assert_eq!(git(root, &["log", "-1", "--format=%s"]), "feat: work", "the merge of the base is not told in the message");
}

/// Remaining markers, a missing file and a branch that moved are refused, and the branch stays as it is.
#[test]
fn an_unfinished_resolution_changes_nothing() {
  let dir = conflicting();
  let root = dir.path();
  let resolution = prepare_resolution(root, "gc-1", "main").unwrap().unwrap();
  let (tip, file) = (git(root, &["rev-parse", "gc-1"]), root.join(&resolution.folder).join("both.txt"));
  assert!(resolution.publish(root).unwrap_err().contains("both.txt"));
  fs::remove_file(&file).unwrap();
  assert!(resolution.publish(root).unwrap_err().contains("both.txt"));
  assert_eq!(git(root, &["rev-parse", "gc-1"]), tip);

  fs::write(&file, "combined\n").unwrap();
  git(root, &["update-ref", "refs/heads/gc-1", "main"]);
  assert!(resolution.publish(root).is_err());
  assert_eq!(git(root, &["rev-parse", "gc-1"]), git(root, &["rev-parse", "main"]));
}

/// The folder gets the combined version only where it held that of the branch; other edits stay.
#[test]
fn the_folder_does_not_take_back_what_the_base_changed() {
  for (here, after) in [("first\nfrom the branch\nlast\n", "combined\n"), ("newer edit\n", "newer edit\n")] {
    let dir = conflicting();
    let root = dir.path();
    fs::write(root.join("both.txt"), here).unwrap();
    let resolution = prepare_resolution(root, "gc-1", "main").unwrap().unwrap();
    assert_eq!(fs::read_to_string(root.join("both.txt")).unwrap(), here);
    fs::write(root.join(&resolution.folder).join("both.txt"), "combined\n").unwrap();
    assert_eq!(resolution.publish(root).unwrap(), None);
    assert_eq!(fs::read_to_string(root.join("both.txt")).unwrap(), after);
  }
}

/// Without a conflict there is nothing to hand out, and content that is no text is left to the user.
#[test]
fn only_text_conflicts_are_handed_out() {
  let dir = conflicting();
  let root = dir.path();
  git(root, &["branch", "gc-2", "main"]);
  assert!(prepare_resolution(root, "gc-2", "main").unwrap().is_none());
  fs::write(root.join("both.txt"), b"a\0b").unwrap();
  git(root, &["commit", "--all", "-m", "Binary"]);
  assert!(prepare_resolution(root, "gc-1", "main").unwrap_err().contains("both.txt"));
  assert!(!root.join(".merge-conflicts").exists());
}

/// A pull request is merged into the base of `origin`, so its conflicts are found although the local base is behind.
#[test]
fn conflicts_with_the_base_on_origin_are_found_while_the_local_one_is_behind() {
  let dir = conflicting();
  let root = dir.path();
  git(root, &["update-ref", "refs/remotes/origin/main", "main"]);
  git(root, &["reset", "--hard", "--quiet", "HEAD~1"]);
  assert_eq!(ws_git::remote_conflicts(root, "gc-1", "main").unwrap(), [PathBuf::from("both.txt"), PathBuf::from("removed.txt")]);
  let resolution = prepare_resolution(root, "gc-1", "main").unwrap().expect("origin's base conflicts");
  fs::write(root.join(&resolution.folder).join("both.txt"), "first\nboth\nlast\n").unwrap();
  resolution.publish(root).unwrap();
  assert!(ws_git::remote_conflicts(root, "gc-1", "main").unwrap().is_empty());
}
