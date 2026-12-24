//! Line counts of the changed files, as the changes list shows them.

use std::{fs, path::Path};

/// Tracked and untracked files are both counted, against the last commit.
#[test]
fn added_and_removed_lines_are_counted_for_each_changed_file() {
  let directory = tempfile::tempdir().unwrap();
  let repository = git2::Repository::init(directory.path()).unwrap();
  fs::write(directory.path().join("kept.txt"), "one\ntwo\n").unwrap();
  let mut index = repository.index().unwrap();
  index.add_path(Path::new("kept.txt")).unwrap();
  index.write().unwrap();
  let tree = repository.find_tree(index.write_tree().unwrap()).unwrap();
  let author = git2::Signature::now("Ada", "ada@example.com").unwrap();
  repository.commit(Some("HEAD"), &author, &author, "initial", &tree, &[]).unwrap();

  fs::write(directory.path().join("kept.txt"), "one\nchanged\nmore\n").unwrap();
  fs::write(directory.path().join("new.txt"), "a\n").unwrap();
  let counts = ws_git::line_counts(directory.path());
  assert_eq!(counts[Path::new("kept.txt")], (2, 1));
  assert_eq!(counts[Path::new("new.txt")], (1, 0));
}

/// A project that is a subfolder of a repository gets counts, under the same paths as its status lists.
#[test]
fn a_subfolder_of_a_repository_has_line_counts() {
  let directory = tempfile::tempdir().unwrap();
  git2::Repository::init(directory.path()).unwrap();
  let folder = directory.path().join("app");
  fs::create_dir(&folder).unwrap();
  fs::write(folder.join("new.txt"), "a\n").unwrap();
  let counts = ws_git::line_counts(&folder);
  assert_eq!(counts[Path::new("app/new.txt")], (1, 0));
}
