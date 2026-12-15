//! Checks listing submodules and their states in disposable repositories.

use std::{fs, path::Path};
use ws_git::{submodules, SubmoduleState};

fn commit_all(repository: &git2::Repository, message: &str) {
  let mut index = repository.index().unwrap();
  index.add_all(["*"], git2::IndexAddOption::DEFAULT, None).unwrap();
  index.write().unwrap();
  let tree = repository.find_tree(index.write_tree().unwrap()).unwrap();
  let signature = git2::Signature::now("Ada", "ada@example.com").unwrap();
  let parent = repository.head().ok().and_then(|head| head.peel_to_commit().ok());
  repository.commit(Some("HEAD"), &signature, &signature, message, &tree, &parent.iter().collect::<Vec<_>>()).unwrap();
}

#[test]
fn a_repository_without_submodules_lists_none() {
  let directory = tempfile::tempdir().unwrap();
  git2::Repository::init(directory.path()).unwrap();
  assert!(submodules(directory.path()).unwrap().is_empty());
}

#[test]
fn a_submodule_is_listed_with_its_state() {
  let directory = tempfile::tempdir().unwrap();
  let library = directory.path().join("library");
  let library_repository = git2::Repository::init(&library).unwrap();
  fs::write(library.join("lib.txt"), "one\n").unwrap();
  commit_all(&library_repository, "library");

  let app = directory.path().join("app");
  let repository = git2::Repository::init(&app).unwrap();
  let mut module = repository.submodule(library.to_str().unwrap(), Path::new("vendor/library"), true).unwrap();
  module.clone(None).unwrap();
  module.add_finalize().unwrap();
  commit_all(&repository, "add the submodule");

  let listed = submodules(&app).unwrap();
  assert_eq!(listed.len(), 1);
  assert_eq!((listed[0].path.as_str(), listed[0].state), ("vendor/library", SubmoduleState::Clean));

  // A change inside the submodule makes it dirty.
  fs::write(app.join("vendor/library/lib.txt"), "changed\n").unwrap();
  assert_eq!(submodules(&app).unwrap()[0].state, SubmoduleState::Dirty);
}
