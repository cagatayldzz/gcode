//! Several conversations change one folder, and each branch gets only what its own conversation changed.

mod common;

use std::{
  fs,
  path::{Path, PathBuf},
  process::Command,
};
use ws_git::{merge_work_branch, part_line_counts, prepare_work_commit, version_diff, FolderWatch, Part};

/// Ten lines, so that changes at both ends do not touch each other.
const LINES: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n";

/// Runs Git in the repository and returns what it printed.
fn git(path: &Path, args: &[&str]) -> String {
  let output = Command::new("git").arg("-C").arg(path).args(args).output().unwrap();
  assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8(output.stdout).unwrap().trim_end().into()
}

/// A trusted repository on `main` with one file of ten lines.
fn repository() -> tempfile::TempDir {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path();
  git(root, &["init", "--initial-branch=main"]);
  for (key, value) in [("user.name", "Test User"), ("user.email", "test@example.com"), ("commit.gpgsign", "false")] {
    git(root, &["config", key, value]);
  }
  fs::write(root.join("shared.txt"), LINES).unwrap();
  git(root, &["add", "."]);
  git(root, &["commit", "-m", "Initial commit"]);
  common::trust(root);
  dir
}

/// Replaces a text in a file of the folder.
fn edit(root: &Path, file: &str, from: &str, to: &str) {
  let text = fs::read_to_string(root.join(file)).unwrap();
  assert!(text.contains(from), "{from:?} is in {file}");
  fs::write(root.join(file), text.replacen(from, to, 1)).unwrap();
}

/// Commits the parts to a branch and returns the files that could not be told apart.
fn commit(root: &Path, branch: &str, parts: &[Part]) -> Vec<PathBuf> {
  let work = prepare_work_commit(root, branch, parts, &[]).unwrap();
  if let Some(commit) = work.commit {
    commit.publish(root, "feat: work", "").unwrap();
  }
  work.tangled
}

/// Two conversations take turns in one file: each branch has its own lines only, and merging one leaves the other's uncommitted.
#[test]
fn each_branch_gets_only_its_own_lines_of_a_shared_file() {
  let dir = repository();
  let root = dir.path();
  // What was there before anybody began belongs to nobody.
  edit(root, "shared.txt", "5\n", "by hand\n");
  let mut watch = FolderWatch::begin(root).unwrap();
  let shared = root.join("shared.txt");
  edit(root, "shared.txt", "1\n", "first\n");
  let mut first = watch.claim(Some(&shared)).unwrap();
  edit(root, "shared.txt", "10\n", "second\n");
  let second = watch.claim(Some(&shared)).unwrap();
  edit(root, "shared.txt", "first\n", "first\nagain\n");
  fs::write(root.join("new.txt"), "new\n").unwrap();
  first.extend(watch.claim(None).unwrap());
  assert!(watch.claim(None).unwrap().is_empty(), "everything has its owner");

  assert!(commit(root, "gc-1", &first).is_empty());
  assert!(commit(root, "gc-2", &second).is_empty());
  assert_eq!(git(root, &["show", "gc-1:shared.txt"]), LINES.replacen("1\n", "first\nagain\n", 1).trim_end());
  assert_eq!(git(root, &["show", "gc-2:shared.txt"]), LINES.replace("10\n", "second").trim_end());
  assert_eq!(git(root, &["ls-tree", "--name-only", "gc-2"]), "shared.txt");
  assert_eq!(git(root, &["diff", "--cached", "--name-only"]), "", "the user's index is left alone");

  let folder = fs::read_to_string(&shared).unwrap();
  merge_work_branch(root, "gc-1", "main").unwrap();
  assert_eq!(fs::read_to_string(&shared).unwrap(), folder);
  assert!(!git(root, &["show", "main:shared.txt"]).contains("second"));
  // The merge is nobody's work, and the other branch still merges cleanly.
  assert!(watch.claim(None).unwrap().is_empty());
  merge_work_branch(root, "gc-2", "main").unwrap();
  assert_eq!(git(root, &["show", "main:shared.txt"]), folder.replace("by hand", "5").trim_end());
}

/// A tool that names its file takes nothing else, so what another conversation is doing stays for that one.
#[test]
fn a_named_file_leaves_the_others_to_their_owners() {
  let dir = repository();
  let root = dir.path();
  let mut watch = FolderWatch::begin(root).unwrap();
  edit(root, "shared.txt", "1\n", "one\n");
  fs::create_dir(root.join("folder")).unwrap();
  fs::write(root.join("folder/other.txt"), "other\n").unwrap();
  let names = |parts: Vec<Part>| parts.into_iter().map(|part| part.file).collect::<Vec<_>>();
  assert!(watch.claim(Some(Path::new("/elsewhere/shared.txt"))).unwrap().is_empty());
  assert_eq!(names(watch.claim(Some(&root.join("shared.txt"))).unwrap()), [PathBuf::from("shared.txt")]);
  assert_eq!(names(watch.claim(None).unwrap()), [PathBuf::from("folder/other.txt")]);
  fs::remove_file(root.join("folder/other.txt")).unwrap();
  let removed = watch.claim(None).unwrap();
  assert!(removed.len() == 1 && removed[0].after.is_none());
}

/// Lines that build on the uncommitted lines of another conversation are reported, and the file can be committed whole.
#[test]
fn work_on_top_of_other_uncommitted_work_is_told() {
  let dir = repository();
  let root = dir.path();
  let mut watch = FolderWatch::begin(root).unwrap();
  edit(root, "shared.txt", "5\n", "theirs\n");
  watch.claim(None).unwrap();
  edit(root, "shared.txt", "theirs\n", "theirs, changed\n");
  fs::write(root.join("mine.txt"), "mine\n").unwrap();
  let parts = watch.claim(None).unwrap();
  let shared = PathBuf::from("shared.txt");
  let work = prepare_work_commit(root, "gc-1", &parts, &[]).unwrap();
  assert_eq!((work.files, work.tangled), (vec![PathBuf::from("mine.txt")], vec![shared.clone()]));
  let work = prepare_work_commit(root, "gc-1", &parts, std::slice::from_ref(&shared)).unwrap();
  assert!(work.tangled.is_empty() && work.files.contains(&shared));
}

/// Another branch in the folder changes files that are nobody's work, and a folder outside Git cannot be watched.
#[test]
fn a_switched_branch_is_nobodys_work() {
  let dir = repository();
  let root = dir.path();
  git(root, &["commit", "--allow-empty", "-m", "Second"]);
  edit(root, "shared.txt", "1\n", "one\n");
  git(root, &["commit", "-am", "Third"]);
  let mut watch = FolderWatch::begin(root).unwrap();
  git(root, &["switch", "--detach", "HEAD~1"]);
  assert!(watch.claim(None).unwrap().is_empty());
  assert!(FolderWatch::begin(tempfile::tempdir().unwrap().path()).is_err());
}

/// The numbers beside a conversation are its own lines: what another one changed in the same file is not among them, and a change
/// that is committed counts no more.
#[test]
fn a_conversation_counts_only_its_own_lines_of_a_shared_file() {
  let dir = repository();
  let root = dir.path();
  let mut watch = FolderWatch::begin(root).unwrap();
  let shared = root.join("shared.txt");
  edit(root, "shared.txt", "1\n", "first\nmore\n");
  let first = watch.claim(Some(&shared)).unwrap();
  edit(root, "shared.txt", "10\n", "second\nand\nmore\n");
  let second = watch.claim(Some(&shared)).unwrap();

  let count = |parts: &[Part]| part_line_counts(root, parts).unwrap()[Path::new("shared.txt")];
  assert_eq!(count(&first), Some((2, 1)));
  assert_eq!(count(&second), Some((3, 1)));
  assert!(commit(root, "gc-1", &first).is_empty());
  merge_work_branch(root, "gc-1", "main").unwrap();
  assert_eq!(count(&first), Some((0, 0)));
  assert_eq!(count(&second), Some((3, 1)));
}

/// A change of a line that only another conversation's uncommitted work has cannot be counted on its own.
#[test]
fn lines_that_build_on_others_are_not_counted_alone() {
  let dir = repository();
  let root = dir.path();
  let mut watch = FolderWatch::begin(root).unwrap();
  let shared = root.join("shared.txt");
  edit(root, "shared.txt", "5\n", "theirs\n");
  watch.claim(Some(&shared)).unwrap();
  edit(root, "shared.txt", "theirs\n", "mine\n");
  let mine = watch.claim(Some(&shared)).unwrap();

  assert_eq!(part_line_counts(root, &mine).unwrap()[Path::new("shared.txt")], None);
}

#[test]
fn a_file_removed_and_written_again_is_nobodys_change() {
  let repository = repository();
  let root = repository.path();
  let file = root.join("shared.txt");
  let content = std::fs::read(&file).unwrap();
  let mut watch = FolderWatch::begin(root).unwrap();

  // Removed when one command ends and back when the next one does.
  std::fs::remove_file(&file).unwrap();
  let removed = watch.claim(None).unwrap();
  assert!(watch.take_restored().is_empty());
  std::fs::write(&file, &content).unwrap();
  assert!(watch.claim(None).unwrap().is_empty(), "the file that is back is not a new one");
  assert_eq!(watch.take_restored(), removed);

  // Back with no further claim to see it.
  std::fs::remove_file(&file).unwrap();
  let removed = watch.claim(None).unwrap();
  std::fs::write(&file, &content).unwrap();
  watch.look_for_restored().unwrap();
  assert_eq!(watch.take_restored(), removed);
  assert!(watch.claim(None).unwrap().is_empty());

  // Written again with other content, which is a change.
  std::fs::remove_file(&file).unwrap();
  watch.claim(None).unwrap();
  std::fs::write(&file, "another\n").unwrap();
  assert_eq!(watch.claim(None).unwrap().len(), 1);
  assert!(watch.take_restored().is_empty());
}

/// The diff of two versions shows a change that is committed by now, with the whole file around it, and names a new file as new.
#[test]
fn two_versions_still_have_a_diff_after_the_commit() {
  let dir = repository();
  let root = dir.path();
  let before = git(root, &["rev-parse", "HEAD:shared.txt"]);
  edit(root, "shared.txt", "5\n", "five\n");
  git(root, &["commit", "-am", "Change"]);
  let after = git(root, &["rev-parse", "HEAD:shared.txt"]);
  let changed = version_diff(root, Path::new("shared.txt"), Some(&before), Some(&after)).unwrap();
  assert!(changed.contains("\n-5\n+five\n"), "{changed}");
  assert!(changed.contains("\n 1\n") && changed.contains("\n 10\n"), "{changed}");
  let added = version_diff(root, Path::new("folder/new.txt"), None, Some(&after)).unwrap();
  assert!(added.contains("new file mode") && added.contains("+++ b/folder/new.txt"), "{added}");
}
