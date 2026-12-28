//! Exercises branch comparison and merges, including divergent history and conflict resolution.

use std::{fs, path::PathBuf};
use ws_git::{compare, compare_choices, merge_branch};

fn repository(name: &str) -> PathBuf {
  let dir = std::env::temp_dir().join(format!("ws-git-compare-{name}-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  let repository = git2::Repository::init_opts(&dir, git2::RepositoryInitOptions::new().initial_head("main").unwrap()).unwrap();
  let mut config = repository.config().unwrap();
  config.set_str("user.name", "Ada").unwrap();
  config.set_str("user.email", "ada@example.com").unwrap();
  dir
}

fn commit_file(dir: &std::path::Path, file: &str, text: &str, message: &str, seconds: i64) {
  fs::write(dir.join(file), text).unwrap();
  let repository = git2::Repository::open(dir).unwrap();
  let mut index = repository.index().unwrap();
  index.add_all(["*"], git2::IndexAddOption::DEFAULT, None).unwrap();
  index.write().unwrap();
  let tree = repository.find_tree(index.write_tree().unwrap()).unwrap();
  let signature = git2::Signature::new("Ada", "ada@example.com", &git2::Time::new(seconds, 0)).unwrap();
  let parent = repository.head().ok().and_then(|head| head.peel_to_commit().ok());
  repository.commit(Some("HEAD"), &signature, &signature, message, &tree, &parent.iter().collect::<Vec<_>>()).unwrap();
}

fn checkout(dir: &std::path::Path, branch: &str) {
  ws_git::switch_branch(dir, branch).unwrap();
}

/// `main` has one commit more than `feature` had when it branched off; `feature` has two of its own.
fn diverged(name: &str) -> PathBuf {
  let dir = repository(name);
  commit_file(&dir, "a.txt", "one\n", "feat: base", 1_000);
  ws_git::create_branch(&dir, "feature").unwrap();
  commit_file(&dir, "b.txt", "b\n", "feat: b", 2_000);
  commit_file(&dir, "c.txt", "c\n", "feat: c", 3_000);
  checkout(&dir, "main");
  commit_file(&dir, "d.txt", "d\n", "fix: d", 4_000);
  dir
}

#[test]
fn comparing_lists_what_each_side_has_that_the_other_lacks() {
  let dir = diverged("sides");
  let found = compare(&dir, "feature", 100).unwrap();
  assert_eq!((found.behind_count, found.ahead_count), (2, 1));
  assert_eq!(found.behind.iter().map(|commit| commit.summary.as_str()).collect::<Vec<_>>(), ["feat: c", "feat: b"]);
  assert_eq!(found.ahead.iter().map(|commit| commit.summary.as_str()).collect::<Vec<_>>(), ["fix: d"]);
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_comparison_lists_only_as_many_commits_as_asked_and_counts_them_all() {
  let dir = diverged("limit");
  let found = compare(&dir, "feature", 1).unwrap();
  assert_eq!((found.behind_count, found.ahead_count), (2, 1));
  assert_eq!(found.behind.iter().map(|commit| commit.summary.as_str()).collect::<Vec<_>>(), ["feat: c"]);
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_choices_leave_out_the_current_branch_and_count_both_ways() {
  let dir = diverged("choices");
  let choices = compare_choices(&dir).unwrap();
  assert_eq!(choices.default, None, "main is the current branch, so only feature is left");
  assert_eq!(choices.branches.len(), 1);
  let feature = &choices.branches[0];
  assert_eq!((feature.name.as_str(), feature.behind, feature.ahead), ("feature", 2, 1));
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn branches_are_listed_newest_commit_first_and_once() {
  let dir = diverged("newest");
  ws_git::create_branch(&dir, "zzz").unwrap();
  commit_file(&dir, "z.txt", "z\n", "feat: z", 6_000);
  checkout(&dir, "main");
  ws_git::create_branch(&dir, "aaa").unwrap();
  commit_file(&dir, "a2.txt", "a\n", "feat: a", 5_000);
  checkout(&dir, "main");
  let choices = compare_choices(&dir).unwrap();
  assert_eq!(choices.branches.iter().map(|branch| branch.name.as_str()).collect::<Vec<_>>(), ["zzz", "aaa", "feature"], "newest commit first");
  assert_eq!(choices.branches[0].time, Some(6_000));
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn merging_brings_the_other_branch_in() {
  let dir = diverged("merge");
  merge_branch(&dir, "feature").unwrap();
  assert!(dir.join("b.txt").exists() && dir.join("c.txt").exists() && dir.join("d.txt").exists());
  let after = compare(&dir, "feature", 100).unwrap();
  assert_eq!(after.behind_count, 0);
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_conflicting_merge_changes_nothing_and_says_which_files() {
  let dir = repository("conflict");
  commit_file(&dir, "a.txt", "one\n", "feat: base", 1_000);
  ws_git::create_branch(&dir, "other").unwrap();
  commit_file(&dir, "a.txt", "other\n", "feat: other", 2_000);
  checkout(&dir, "main");
  commit_file(&dir, "a.txt", "main\n", "feat: main", 3_000);
  let error = merge_branch(&dir, "other").unwrap_err();
  assert!(error.contains("a.txt") && error.contains("Nothing was changed"), "{error}");
  assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "main\n");
  assert!(!dir.join(".git").join("MERGE_HEAD").exists());
  fs::remove_dir_all(dir).unwrap();
}

/// Uncommitted edits to a file the merge would change make git refuse; the message names the file and says to commit or stash.
#[test]
fn a_merge_blocked_by_local_changes_names_the_files() {
  let dir = repository("local-changes");
  commit_file(&dir, "a.txt", "one\n", "feat: base", 1_000);
  ws_git::create_branch(&dir, "other").unwrap();
  commit_file(&dir, "a.txt", "other\n", "feat: other", 2_000);
  checkout(&dir, "main");
  fs::write(dir.join("a.txt"), "local edit\n").unwrap();
  let error = merge_branch(&dir, "other").unwrap_err();
  assert!(error.contains("\n• a.txt") && error.contains("Commit or stash"), "{error}");
  assert!(!error.contains("Aborting") && !error.contains("strategy"), "{error}");
  assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "local edit\n");
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn starting_a_merge_blocked_by_local_changes_names_the_files() {
  let dir = repository("start-local-changes");
  commit_file(&dir, "a.txt", "one\n", "feat: base", 1_000);
  ws_git::create_branch(&dir, "other").unwrap();
  commit_file(&dir, "a.txt", "other\n", "feat: other", 2_000);
  checkout(&dir, "main");
  fs::write(dir.join("a.txt"), "local edit\n").unwrap();
  let Err(error) = ws_git::start_merge(&dir, "other", "main") else { panic!("the merge should be refused") };
  assert!(error.contains("\n• a.txt") && error.contains("Commit or stash"), "{error}");
  assert!(!error.contains("Aborting") && !error.contains("strategy"), "{error}");
  assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "local edit\n");
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn merging_over_local_changes_sets_them_aside_and_opens_the_conflicts() {
  use ws_git::{start_merge_over_local_changes, MergeOutcome};

  let dir = repository("stash-merge");
  commit_file(&dir, "a.txt", "base\n", "base", 1_000);
  ws_git::create_branch(&dir, "other").unwrap();
  commit_file(&dir, "a.txt", "other\n", "other", 2_000);
  checkout(&dir, "main");
  commit_file(&dir, "a.txt", "main\n", "main", 3_000);
  fs::write(dir.join("a.txt"), "local edit\n").unwrap();
  assert!(ws_git::start_merge(&dir, "other", "main").is_err());
  let MergeOutcome::Conflicted(state) = start_merge_over_local_changes(&dir, "other", "main").unwrap() else { panic!("expected a conflict") };
  assert_eq!(state.files[0].path, "a.txt");
  assert!(ws_git::has_stash(&dir, "main"));
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_name_that_looks_like_an_option_is_refused() {
  let dir = repository("option");
  commit_file(&dir, "a.txt", "one\n", "feat: base", 1_000);
  assert!(merge_branch(&dir, "--abort").is_err());
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_pending_add_add_merge_supports_choosing_either_side_and_undo() {
  use ws_git::{start_merge, MergeOutcome, MergeSide};

  let dir = repository("add-add");
  commit_file(&dir, "base.txt", "base\n", "base", 1_000);
  ws_git::create_branch(&dir, "other").unwrap();
  commit_file(&dir, "conflict.txt", "theirs\n", "other", 2_000);
  checkout(&dir, "main");
  commit_file(&dir, "conflict.txt", "ours\n", "main", 3_000);

  assert_eq!(compare(&dir, "other", 100).unwrap().conflict_count, Some(1));
  assert!(!dir.join(".git/MERGE_HEAD").exists());
  let MergeOutcome::Conflicted(state) = start_merge(&dir, "other", "main").unwrap() else { panic!("expected a conflict") };
  assert_eq!(state.files[0].path, "conflict.txt");
  assert!(state.finish(&dir, false).is_err());

  let resolved = state.resolve(&dir, "conflict.txt", MergeSide::Incoming).unwrap();
  assert!(resolved.files.is_empty());
  assert_eq!(fs::read_to_string(dir.join("conflict.txt")).unwrap(), "theirs\n");
  let reopened = resolved.undo(&dir, "conflict.txt").unwrap();
  assert_eq!(reopened.files.len(), 1);
  let resolved = reopened.resolve(&dir, "conflict.txt", MergeSide::Current).unwrap();
  resolved.finish(&dir, false).unwrap();

  let repository = git2::Repository::open(&dir).unwrap();
  assert_eq!(repository.head().unwrap().peel_to_commit().unwrap().parent_count(), 2);
  assert_eq!(fs::read_to_string(dir.join("conflict.txt")).unwrap(), "ours\n");
  assert!(!dir.join(".git/MERGE_HEAD").exists());
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn aborting_a_pending_merge_restores_the_current_branch() {
  use ws_git::{start_merge, MergeOutcome};

  let dir = repository("abort-pending");
  commit_file(&dir, "a.txt", "base\n", "base", 1_000);
  ws_git::create_branch(&dir, "other").unwrap();
  commit_file(&dir, "a.txt", "other\n", "other", 2_000);
  checkout(&dir, "main");
  commit_file(&dir, "a.txt", "main\n", "main", 3_000);
  let MergeOutcome::Conflicted(merge) = start_merge(&dir, "other", "main").unwrap() else { panic!("expected a conflict") };
  merge.finish(&dir, true).unwrap();
  assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "main\n");
  assert!(!dir.join(".git/MERGE_HEAD").exists());
  fs::remove_dir_all(dir).unwrap();
}
