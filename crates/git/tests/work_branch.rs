//! Work in a shared folder goes to a branch and back without a checkout, and nobody else's changes are touched.

mod common;

use std::{
  fs,
  path::{Path, PathBuf},
  process::Command,
};
use ws_git::{
  branch_message, main_branch, merge_work_branch, merged_on_remote, missing_on_branch, next_work_branch, prepare_branch_commit, project_code,
  push_branch, review_branch,
};

/// Runs Git in the repository and returns what it printed.
fn git(path: &Path, args: &[&str]) -> String {
  let output = Command::new("git").arg("-C").arg(path).args(args).output().unwrap();
  assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8(output.stdout).unwrap().trim_end().into()
}

/// A trusted repository on `main` with three committed files.
fn repository() -> tempfile::TempDir {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path();
  git(root, &["init", "--initial-branch=main"]);
  git(root, &["config", "user.name", "Test User"]);
  git(root, &["config", "user.email", "test@example.com"]);
  git(root, &["config", "commit.gpgsign", "false"]);
  fs::create_dir(root.join("old")).unwrap();
  for (name, text) in [("mine.txt", "one\n"), ("other.txt", "one\n"), ("old/gone.txt", "bye\n")] {
    fs::write(root.join(name), text).unwrap();
  }
  git(root, &["add", "--", "."]);
  git(root, &["commit", "-m", "Initial commit"]);
  common::trust(root);
  dir
}

/// Commits the files to `branch`.
fn to_branch(root: &Path, branch: &str, files: &[&str]) {
  let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
  prepare_branch_commit(root, branch, &files).unwrap().publish(root, "feat: work", "").unwrap();
}

/// The code comes from the words of the name, and the number follows the highest one used.
#[test]
fn a_branch_is_named_after_the_project() {
  for (name, code) in [("gCode", "gc"), ("gcode", "gc"), ("great-code", "gc"), ("My Web App", "mwa"), ("x", "x"), ("…", "work")] {
    assert_eq!(project_code(name), code, "{name}");
  }
  let dir = repository();
  assert_eq!(next_work_branch(dir.path(), "gc", &[]).unwrap(), "gc-1");
  for branch in ["gc-2", "gc-10", "gc-notes", "other-40"] {
    git(dir.path(), &["branch", branch]);
  }
  git(dir.path(), &["update-ref", "refs/remotes/origin/gc-12", "HEAD"]);
  assert_eq!(next_work_branch(dir.path(), "gc", &[]).unwrap(), "gc-13");
  // A name another conversation keeps is taken, also before its branch exists.
  assert_eq!(next_work_branch(dir.path(), "gc", &["gc-13".into(), "other-99".into()]).unwrap(), "gc-14");
}

/// Only the chosen files are on the branch; the folder, the checked-out branch and the index stay as they were.
#[test]
fn committing_to_a_branch_leaves_the_folder_alone() {
  let dir = repository();
  let root = dir.path();
  fs::write(root.join("mine.txt"), "two\n").unwrap();
  fs::write(root.join("new[1].txt"), "new\n").unwrap();
  fs::remove_file(root.join("old/gone.txt")).unwrap();
  fs::write(root.join("other.txt"), "someone else\n").unwrap();
  git(root, &["add", "--", "other.txt"]);
  let (head, status) = (git(root, &["rev-parse", "HEAD"]), git(root, &["status", "--porcelain"]));

  let files: Vec<PathBuf> = ["mine.txt", "new[1].txt", "old/gone.txt"].map(PathBuf::from).into();
  let commit = prepare_branch_commit(root, "gc-1", &files).unwrap();
  assert!(commit.diff.contains("+two") && !commit.diff.contains("someone else"), "{}", commit.diff);
  assert!(!ws_git::has_branch(root, "gc-1"), "nothing is made before the message is there");
  commit.publish(root, "feat: work", "Why.").unwrap();

  assert_eq!(git(root, &["rev-parse", "HEAD"]), head);
  assert_eq!(git(root, &["branch", "--show-current"]), "main");
  assert_eq!(git(root, &["status", "--porcelain"]), status);
  assert_eq!(git(root, &["log", "-1", "--format=%B", "gc-1"]).trim(), "feat: work\n\nWhy.");
  assert_eq!(git(root, &["show", "gc-1:mine.txt"]), "two");
  assert_eq!(git(root, &["show", "gc-1:other.txt"]), "one");
  assert_eq!(git(root, &["ls-tree", "-r", "--name-only", "gc-1"]), "mine.txt\nnew[1].txt\nother.txt");
}

/// More work goes on top of the same branch, and work that is there already is refused.
#[test]
fn further_work_is_added_to_the_branch() {
  let dir = repository();
  let root = dir.path();
  fs::write(root.join("mine.txt"), "two\n").unwrap();
  to_branch(root, "gc-1", &["mine.txt"]);
  assert!(prepare_branch_commit(root, "gc-1", &["mine.txt".into()]).is_err());
  fs::write(root.join("mine.txt"), "three\n").unwrap();
  to_branch(root, "gc-1", &["mine.txt"]);
  assert_eq!(git(root, &["rev-list", "--count", "main..gc-1"]), "2");
}

/// Two commits prepared for the same new branch do not overwrite each other.
#[test]
fn a_branch_that_appeared_meanwhile_is_not_overwritten() {
  let dir = repository();
  let root = dir.path();
  fs::write(root.join("mine.txt"), "two\n").unwrap();
  let commit = prepare_branch_commit(root, "gc-1", &["mine.txt".into()]).unwrap();
  git(root, &["branch", "gc-1"]);
  assert!(commit.publish(root, "feat: work", "").is_err());
  assert_eq!(git(root, &["rev-parse", "gc-1"]), git(root, &["rev-parse", "main"]));
}

/// The merged work turns from uncommitted into committed, and the changes of others stay as they are, staged ones too.
#[test]
fn merging_settles_the_folder_and_keeps_other_changes() {
  let dir = repository();
  let root = dir.path();
  fs::write(root.join("mine.txt"), "two\n").unwrap();
  fs::write(root.join("new.txt"), "new\n").unwrap();
  fs::remove_file(root.join("old/gone.txt")).unwrap();
  to_branch(root, "gc-1", &["mine.txt", "new.txt", "old/gone.txt"]);
  fs::write(root.join("other.txt"), "someone else\n").unwrap();
  git(root, &["add", "--", "other.txt"]);

  let review = review_branch(root, "gc-1", "main").unwrap();
  assert_eq!((review.commits, review.files.len(), review.conflicts.len()), (1, 3, 0));
  let merge = merge_work_branch(root, "gc-1", "main").unwrap();

  assert_eq!(merge, ws_git::BranchMerge::default());
  assert_eq!(git(root, &["status", "--porcelain"]), "M  other.txt");
  // The only commit of the branch is taken as it is: no merge commit, and no copy of it.
  assert_eq!(git(root, &["rev-list", "--count", "main"]), "2");
  assert_eq!(git(root, &["rev-parse", "main"]), git(root, &["rev-parse", "gc-1"]));
  assert_eq!(git(root, &["show", "main:mine.txt"]), "two");
  assert!(!root.join(".git/index.lock").exists());
  // Merging once more has nothing to do.
  let head = git(root, &["rev-parse", "main"]);
  merge_work_branch(root, "gc-1", "main").unwrap();
  assert_eq!(git(root, &["rev-parse", "main"]), head);
}

/// Several commits reach the base as a single one that lists them, and merging the branch again adds nothing.
#[test]
fn a_branch_with_several_commits_is_merged_as_one() {
  let dir = repository();
  let root = dir.path();
  for (text, summary) in [("two\n", "feat: two"), ("three\n", "fix: three")] {
    fs::write(root.join("mine.txt"), text).unwrap();
    prepare_branch_commit(root, "gc-1", &["mine.txt".into()]).unwrap().publish(root, summary, "Details").unwrap();
  }
  let before = git(root, &["rev-parse", "main"]);

  merge_work_branch(root, "gc-1", "main").unwrap();

  assert_eq!(git(root, &["rev-list", "--parents", "-1", "main"]).split(' ').skip(1).collect::<Vec<_>>(), [before.as_str()]);
  assert_eq!(git(root, &["log", "-1", "--format=%B", "main"]), "feat: two\n\n- feat: two\n- fix: three");
  assert_eq!(git(root, &["show", "main:mine.txt"]), "three");
  assert_eq!(git(root, &["status", "--porcelain"]), "");
  let head = git(root, &["rev-parse", "main"]);
  assert!(review_branch(root, "gc-1", "main").unwrap().files.is_empty());
  merge_work_branch(root, "gc-1", "main").unwrap();
  assert_eq!(git(root, &["rev-parse", "main"]), head);
}

/// A single commit keeps its whole message when the base moved on, also when the base is not checked out.
// The pull request of a branch is named by its commits, not by anything said in the conversation.
#[test]
fn a_pull_request_is_named_by_the_commits_of_its_branch() {
  let repo = repository();
  let root = repo.path();
  let base = git(root, &["branch", "--show-current"]);
  let base = base.trim();
  fs::write(root.join("first.txt"), "first\n").unwrap();
  to_branch(root, "gc-1", &["first.txt"]);
  let subject = git(root, &["log", "-1", "--format=%s", "gc-1"]);
  let (title, description) = branch_message(root, "gc-1", base).unwrap();
  assert_eq!((title.as_str(), description.as_str()), (subject.trim(), ""));

  fs::write(root.join("second.txt"), "second\n").unwrap();
  to_branch(root, "gc-1", &["second.txt"]);
  let (title, description) = branch_message(root, "gc-1", base).unwrap();
  assert_eq!(title, subject.trim());
  assert_eq!(description.lines().count(), 2);
}

#[test]
fn a_single_commit_keeps_its_message_on_a_base_that_moved() {
  let dir = repository();
  let root = dir.path();
  fs::write(root.join("mine.txt"), "two\n").unwrap();
  prepare_branch_commit(root, "gc-1", &["mine.txt".into()]).unwrap().publish(root, "feat: two", "Details").unwrap();
  fs::write(root.join("other.txt"), "two\n").unwrap();
  git(root, &["commit", "-m", "Meanwhile", "--", "other.txt"]);
  git(root, &["switch", "-c", "elsewhere"]);

  merge_work_branch(root, "gc-1", "main").unwrap();

  assert_eq!(git(root, &["log", "-1", "--format=%B", "main"]), "feat: two\n\nDetails");
  assert_eq!(git(root, &["rev-list", "--count", "main"]), "3");
  assert_eq!(git(root, &["rev-list", "--count", "--merges", "main"]), "0");
  assert_eq!((git(root, &["show", "main:mine.txt"]), git(root, &["show", "main:other.txt"])), ("two".into(), "two".into()));
}

/// A folder without the work, such as one it was discarded in, gets the merged files.
#[test]
fn merging_brings_the_work_to_a_clean_folder() {
  let dir = repository();
  let root = dir.path();
  fs::write(root.join("mine.txt"), "two\n").unwrap();
  fs::create_dir(root.join("fresh")).unwrap();
  fs::write(root.join("fresh/new.txt"), "new\n").unwrap();
  fs::remove_file(root.join("old/gone.txt")).unwrap();
  to_branch(root, "gc-1", &["mine.txt", "fresh/new.txt", "old/gone.txt"]);
  git(root, &["checkout", "--", "."]);
  fs::remove_dir_all(root.join("fresh")).unwrap();

  merge_work_branch(root, "gc-1", "main").unwrap();

  assert_eq!(git(root, &["status", "--porcelain"]), "");
  assert_eq!(fs::read_to_string(root.join("mine.txt")).unwrap(), "two\n");
  assert_eq!(fs::read_to_string(root.join("fresh/new.txt")).unwrap(), "new\n");
  assert!(!root.join("old").exists());
}

/// Newer edits of a merged file are neither lost nor committed.
#[test]
fn merging_keeps_newer_edits_uncommitted() {
  let dir = repository();
  let root = dir.path();
  fs::write(root.join("mine.txt"), "two\n").unwrap();
  to_branch(root, "gc-1", &["mine.txt"]);
  fs::write(root.join("mine.txt"), "two\nthree\n").unwrap();

  let merge = merge_work_branch(root, "gc-1", "main").unwrap();

  assert_eq!(merge.kept, [PathBuf::from("mine.txt")]);
  assert_eq!(fs::read_to_string(root.join("mine.txt")).unwrap(), "two\nthree\n");
  assert_eq!(git(root, &["show", "main:mine.txt"]), "two");
  assert_eq!(git(root, &["status", "--porcelain"]), " M mine.txt");
}

/// The branch that is open in the folder is merged into the main one without a checkout; uncommitted files stay.
#[test]
fn the_open_branch_is_merged_into_one_that_is_not_checked_out() {
  let dir = repository();
  let root = dir.path();
  git(root, &["switch", "-c", "feature"]);
  assert_eq!(main_branch(root).as_deref(), Some("main"));
  fs::write(root.join("mine.txt"), "two\n").unwrap();
  git(root, &["commit", "-am", "Work"]);
  fs::write(root.join("other.txt"), "someone else\n").unwrap();
  assert_eq!(review_branch(root, "feature", "main").unwrap().commits, 1);

  merge_work_branch(root, "feature", "main").unwrap();

  assert_eq!(git(root, &["show", "main:mine.txt"]), "two");
  assert_eq!(git(root, &["show", "main:other.txt"]), "one");
  assert_eq!(git(root, &["branch", "--show-current"]), "feature");
  assert_eq!(git(root, &["status", "--porcelain"]), " M other.txt");
}

/// Only files whose content the branch lacks need another commit.
#[test]
fn work_that_is_on_the_branch_is_not_missing() {
  let dir = repository();
  let root = dir.path();
  fs::write(root.join("mine.txt"), "two\n").unwrap();
  fs::write(root.join("new.txt"), "new\n").unwrap();
  fs::remove_file(root.join("old/gone.txt")).unwrap();
  let files = ["mine.txt", "new.txt", "old/gone.txt", "other.txt"].map(PathBuf::from);
  to_branch(root, "gc-1", &["mine.txt", "new.txt", "old/gone.txt"]);
  assert!(missing_on_branch(root, "gc-1", &files).unwrap().is_empty());
  fs::write(root.join("mine.txt"), "three\n").unwrap();
  fs::write(root.join("other.txt"), "two\n").unwrap();
  let missing = missing_on_branch(root, "gc-1", &files).unwrap();
  assert_eq!(missing, ["mine.txt", "other.txt"].map(PathBuf::from).into());
}

/// Conflicts and content that is only staged stop the merge before anything changes.
#[test]
fn a_merge_that_cannot_be_done_changes_nothing() {
  let dir = repository();
  let root = dir.path();
  fs::write(root.join("mine.txt"), "two\n").unwrap();
  to_branch(root, "gc-1", &["mine.txt"]);

  fs::write(root.join("mine.txt"), "staged\n").unwrap();
  git(root, &["add", "--", "mine.txt"]);
  fs::write(root.join("mine.txt"), "two\n").unwrap();
  let head = git(root, &["rev-parse", "main"]);
  assert!(merge_work_branch(root, "gc-1", "main").unwrap_err().contains("staged"));
  assert_eq!(git(root, &["show", ":mine.txt"]), "staged");
  assert_eq!(git(root, &["rev-parse", "main"]), head);

  fs::write(root.join("mine.txt"), "different\n").unwrap();
  git(root, &["commit", "-am", "Another change"]);
  let head = git(root, &["rev-parse", "main"]);
  assert_eq!(review_branch(root, "gc-1", "main").unwrap().conflicts, [PathBuf::from("mine.txt")]);
  assert!(merge_work_branch(root, "gc-1", "main").unwrap_err().contains("conflicts"));
  assert_eq!(git(root, &["rev-parse", "main"]), head);
  assert_eq!(git(root, &["status", "--porcelain"]), "");

  // Nor when the branch it goes to is not checked out.
  git(root, &["switch", "-c", "elsewhere"]);
  assert!(merge_work_branch(root, "gc-1", "main").unwrap_err().contains("conflicts"));
  assert_eq!(git(root, &["rev-parse", "main"]), head);
}

/// A branch that is not checked out is pushed, and counts as merged once the remote's base has its work, also as a squash.
#[test]
fn a_pushed_branch_is_found_merged_on_the_remote() {
  let dir = repository();
  let root = dir.path();
  let remote = tempfile::tempdir().unwrap();
  git(remote.path(), &["init", "--bare", "--initial-branch=main"]);
  git(root, &["remote", "add", "origin", &remote.path().display().to_string()]);
  git(root, &["push", "--set-upstream", "origin", "main"]);
  let main = git(root, &["rev-parse", "main"]);
  fs::write(root.join("mine.txt"), "two\n").unwrap();
  to_branch(root, "gc-1", &["mine.txt"]);

  push_branch(root, "gc-1", None, |_| {}).unwrap();
  assert_eq!(git(root, &["rev-parse", "origin/gc-1"]), git(root, &["rev-parse", "gc-1"]));
  assert_eq!(git(root, &["branch", "--show-current"]), "main");
  assert_eq!(git(root, &["rev-parse", "main"]), main);
  assert!(!merged_on_remote(root, "gc-1", "main"));

  // The remote gets the same change as a commit of its own, as a squashed pull request does.
  let squashed = git(root, &["commit-tree", "gc-1^{tree}", "-p", "main", "-m", "Squashed"]);
  git(root, &["push", "origin", &format!("{squashed}:refs/heads/main")]);
  git(root, &["fetch", "origin"]);
  assert!(merged_on_remote(root, "gc-1", "main"));
}

/// The branch of a squashed pull request is replaced by the next work of the same name; work that only the remote has is kept.
#[test]
fn a_branch_name_is_used_again_after_its_squash() {
  let dir = repository();
  let root = dir.path();
  let remote = tempfile::tempdir().unwrap();
  git(remote.path(), &["init", "--bare", "--initial-branch=main"]);
  git(root, &["remote", "add", "origin", &remote.path().display().to_string()]);
  git(root, &["push", "--set-upstream", "origin", "main"]);
  fs::write(root.join("mine.txt"), "two\n").unwrap();
  to_branch(root, "gc-1", &["mine.txt"]);
  push_branch(root, "gc-1", None, |_| {}).unwrap();

  // Work that no other branch has is not overwritten.
  let next = git(root, &["commit-tree", "main^{tree}", "-p", "main", "-m", "Next"]);
  git(root, &["update-ref", "refs/heads/gc-1", &next]);
  assert!(push_branch(root, "gc-1", None, |_| {}).is_err());

  // The first work is squashed into main, and main changes the same file again.
  let squashed = git(root, &["commit-tree", "origin/gc-1^{tree}", "-p", "main", "-m", "Squashed"]);
  git(root, &["update-ref", "refs/heads/main", &squashed]);
  fs::write(root.join("mine.txt"), "three\n").unwrap();
  git(root, &["commit", "-am", "Later"]);
  git(root, &["push", "origin", "main"]);

  push_branch(root, "gc-1", None, |_| {}).unwrap();
  assert_eq!(git(remote.path(), &["rev-parse", "gc-1"]), next);
}
