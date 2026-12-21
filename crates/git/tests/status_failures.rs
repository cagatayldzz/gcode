//! Checks that a status summary never reports a clean or synchronized repository when reading the state failed.

use std::{fs, path::Path};
use ws_git::summary;

/// A repository with one commit on `main`.
fn committed(dir: &Path) -> git2::Repository {
  let repository = git2::Repository::init_opts(dir, git2::RepositoryInitOptions::new().initial_head("main").unwrap()).unwrap();
  fs::write(dir.join("a.txt"), "a").unwrap();
  let signature = git2::Signature::now("Test", "test@example.com").unwrap();
  let mut index = repository.index().unwrap();
  index.add_path(Path::new("a.txt")).unwrap();
  index.write().unwrap();
  let tree = repository.find_tree(index.write_tree().unwrap()).unwrap();
  repository.commit(Some("HEAD"), &signature, &signature, "first", &tree, &[]).unwrap();
  drop(tree);
  repository
}

/// Points the remote branch at an id the object database does not hold, written as the file Git itself would write. The library
/// refuses to create such a reference, but a damaged or half fetched repository can have one.
fn point_remote_branch_at_a_missing_commit(dir: &Path) {
  let folder = dir.join(".git/refs/remotes/origin");
  fs::create_dir_all(&folder).unwrap();
  fs::write(folder.join("main"), "1234567890123456789012345678901234567890\n").unwrap();
}

#[test]
fn a_clean_and_a_dirty_repository_are_known() {
  let dir = tempfile::tempdir().unwrap();
  committed(dir.path());
  let clean = summary(dir.path()).unwrap();
  assert!(clean.is_known() && clean.problem().is_none());
  assert_eq!(clean.changed(), 0);
  fs::write(dir.path().join("b.txt"), "b").unwrap();
  let dirty = summary(dir.path()).unwrap();
  assert!(dirty.is_known());
  assert_eq!(dirty.changed(), 1);
}

#[test]
fn an_unreadable_index_is_unknown_and_not_clean() {
  let dir = tempfile::tempdir().unwrap();
  committed(dir.path());
  fs::write(dir.path().join("b.txt"), "b").unwrap();
  fs::write(dir.path().join(".git/index"), "this is not an index").unwrap();
  let found = summary(dir.path()).unwrap();
  assert!(!found.is_known());
  assert!(found.status_error.as_deref().unwrap().contains("Could not read the working tree status"), "{:?}", found.status_error);
  assert_eq!(found.problem(), found.status_error.as_deref());
  // No badge for a state nobody saw.
  assert_eq!(ws_git::quick_status(dir.path()), None);
}

#[test]
fn a_failed_refresh_keeps_the_last_known_changes_marked_as_stale() {
  let dir = tempfile::tempdir().unwrap();
  committed(dir.path());
  fs::write(dir.path().join("b.txt"), "b").unwrap();
  let before = summary(dir.path()).unwrap();
  fs::write(dir.path().join(".git/index"), "this is not an index").unwrap();
  let failed = summary(dir.path()).unwrap();
  assert!(failed.changes.is_empty());
  let kept = failed.keep_last_known(Some(&before));
  assert_eq!(kept.changes, before.changes);
  assert!(!kept.is_known(), "the error stays so the values show as stale");
}

#[test]
fn a_failed_commit_count_is_unknown_and_not_in_sync() {
  let dir = tempfile::tempdir().unwrap();
  let repository = committed(dir.path());
  repository.remote("origin", "https://example.com/owner/project.git").unwrap();
  let mut config = repository.config().unwrap();
  config.set_str("branch.main.remote", "origin").unwrap();
  config.set_str("branch.main.merge", "refs/heads/main").unwrap();
  // The remote branch points at a commit this repository does not have, so the walk cannot be made.
  point_remote_branch_at_a_missing_commit(dir.path());
  let found = summary(dir.path()).unwrap();
  let sync = found.sync.as_ref().unwrap();
  assert!(sync.upstream);
  assert!(sync.counts_error.is_some() && !found.is_known(), "{sync:?}");
  assert_eq!((sync.ahead, sync.behind), (0, 0));
  assert_eq!(found.status_error, None, "the working tree itself was read");
  assert_eq!(ws_git::quick_status(dir.path()), None);
}

#[test]
fn counts_from_before_a_failed_count_are_carried_over() {
  let dir = tempfile::tempdir().unwrap();
  let repository = committed(dir.path());
  repository.remote("origin", "https://example.com/owner/project.git").unwrap();
  let mut config = repository.config().unwrap();
  config.set_str("branch.main.remote", "origin").unwrap();
  config.set_str("branch.main.merge", "refs/heads/main").unwrap();
  let head = repository.head().unwrap().target().unwrap();
  repository.reference("refs/remotes/origin/main", head, true, "test").unwrap();
  let healthy = summary(dir.path()).unwrap();
  assert!(healthy.is_known());
  let mut previous = healthy.clone();
  previous.sync.as_mut().unwrap().ahead = 3;
  point_remote_branch_at_a_missing_commit(dir.path());
  let kept = summary(dir.path()).unwrap().keep_last_known(Some(&previous));
  assert_eq!(kept.sync.as_ref().unwrap().ahead, 3);
  assert!(!kept.is_known());
}
