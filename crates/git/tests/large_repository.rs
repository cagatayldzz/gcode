//! A repository with thousands of files and hundreds of commits: reading its state must stay correct and within generous time limits.
//! The limits are many times what a laptop needs, so a slow runner does not fail them but an accidental quadratic walk does.

use std::{
  fs,
  path::Path,
  time::{Duration, Instant},
};
use ws_git::{file_history, summary};

const FILES: usize = 3_000;
const COMMITS: usize = 300;

/// Writes `FILES` files and `COMMITS` commits that each touch `hot.txt` and one more file.
fn build(dir: &Path) {
  let repository = git2::Repository::init_opts(dir, git2::RepositoryInitOptions::new().initial_head("main")).unwrap();
  for index in 0..FILES {
    let folder = dir.join(format!("module_{:02}", index % 50));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(format!("file_{index}.txt")), format!("file {index}\n")).unwrap();
  }
  let signature = |seconds: i64| git2::Signature::new("Ada", "ada@example.com", &git2::Time::new(seconds, 0)).unwrap();
  let mut parent: Option<git2::Oid> = None;
  for commit in 0..COMMITS {
    fs::write(dir.join("hot.txt"), format!("revision {commit}\n")).unwrap();
    fs::write(dir.join(format!("module_{:02}", commit % 50)).join(format!("file_{commit}.txt")), format!("changed in {commit}\n")).unwrap();
    let mut index = repository.index().unwrap();
    index.add_all(["*"], git2::IndexAddOption::DEFAULT, None).unwrap();
    index.write().unwrap();
    let tree = repository.find_tree(index.write_tree().unwrap()).unwrap();
    let parents: Vec<git2::Commit> = parent.iter().map(|id| repository.find_commit(*id).unwrap()).collect();
    let id = repository
      .commit(
        Some("HEAD"),
        &signature(1_000 + commit as i64),
        &signature(1_000 + commit as i64),
        &format!("commit {commit}"),
        &tree,
        &parents.iter().collect::<Vec<_>>(),
      )
      .unwrap();
    parent = Some(id);
  }
}

#[test]
fn status_and_history_of_a_large_repository_are_correct_and_bounded() {
  let directory = tempfile::tempdir().unwrap();
  let dir = directory.path();
  build(dir);

  // Nothing changed after the last commit.
  let started = Instant::now();
  let clean = summary(dir).unwrap();
  assert_eq!((clean.branch.as_str(), clean.changed()), ("main", 0));
  assert!(started.elapsed() < Duration::from_secs(30), "summary took {:?}", started.elapsed());

  // One edit and one new file among three thousand are the only changes reported.
  fs::write(dir.join("hot.txt"), "edited\n").unwrap();
  fs::write(dir.join("new.txt"), "new\n").unwrap();
  let started = Instant::now();
  assert_eq!(summary(dir).unwrap().changed(), 2);
  assert!(started.elapsed() < Duration::from_secs(30), "summary took {:?}", started.elapsed());

  // The history of a file that every commit touched is read up to the limit asked for, newest first.
  let started = Instant::now();
  let history = file_history(&dir.join("hot.txt"), 100).unwrap();
  assert_eq!(history.len(), 100);
  assert_eq!(history[0].summary, format!("commit {}", COMMITS - 1));
  assert!(started.elapsed() < Duration::from_secs(30), "history took {:?}", started.elapsed());
}
