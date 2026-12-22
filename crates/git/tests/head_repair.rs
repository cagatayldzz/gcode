//! A repository whose HEAD names a missing branch is put right in one step.

use git2::{Repository, RepositoryInitOptions};
use std::path::Path;
use ws_git::{head_repair, repair_head, HeadRepair};

/// A repository on `main` with no commits and an identity of its own.
fn empty_repository(path: &Path) -> Repository {
  let mut options = RepositoryInitOptions::new();
  options.initial_head("main").unwrap();
  let repository = Repository::init_opts(path, &options).unwrap();
  let mut config = repository.config().unwrap();
  config.set_str("user.name", "Test").unwrap();
  config.set_str("user.email", "test@example.com").unwrap();
  config.set_bool("commit.gpgsign", false).unwrap();
  repository
}

/// Without commits the first one is empty: a staged file is neither committed nor unstaged.
#[test]
fn a_repository_without_commits_gets_an_empty_first_one() {
  let folder = tempfile::tempdir().unwrap();
  let repository = empty_repository(folder.path());
  std::fs::write(folder.path().join("staged.txt"), "kept").unwrap();
  let mut index = repository.index().unwrap();
  index.add_path(Path::new("staged.txt")).unwrap();
  index.write().unwrap();

  assert_eq!(head_repair(folder.path()), Some(HeadRepair::FirstCommit));
  repair_head(folder.path(), &HeadRepair::FirstCommit).unwrap();

  let commit = repository.head().unwrap().peel_to_commit().unwrap();
  assert_eq!(commit.tree().unwrap().len(), 0);
  assert!(repository.status_file(Path::new("staged.txt")).unwrap().is_index_new());
  assert_eq!(head_repair(folder.path()), None);
  // A button drawn before the repair does nothing afterwards.
  assert!(repair_head(folder.path(), &HeadRepair::FirstCommit).is_err());
}

/// With HEAD on a branch that is gone, the repository goes to one that exists.
#[test]
fn a_head_on_a_missing_branch_switches_to_an_existing_one() {
  let folder = tempfile::tempdir().unwrap();
  let repository = empty_repository(folder.path());
  repair_head(folder.path(), &HeadRepair::FirstCommit).unwrap();
  let commit = repository.head().unwrap().peel_to_commit().unwrap();
  repository.branch("master", &commit, false).unwrap();
  repository.set_head("refs/heads/gone").unwrap();

  // `main` comes before `master`.
  assert_eq!(head_repair(folder.path()), Some(HeadRepair::Switch("main".into())));
  repair_head(folder.path(), &HeadRepair::Switch("main".into())).unwrap();
  assert_eq!(repository.head().unwrap().shorthand().unwrap(), "main");
}
