//! A repository with thousands of files and hundreds of commits: reading its state must stay correct and within generous time limits.
//! The limits are many times what a laptop needs, so a slow runner does not fail them but an accidental quadratic walk does.

use std::{
  fs,
  path::Path,
  time::{Duration, Instant},
};
use ws_git::{branches, commit, file_history, search_commits, summary, SearchKind};

const FILES: usize = 3_000;
const COMMITS: usize = 300;

/// What a slow shared runner may take for one read: many times what a laptop needs.
const LIMIT: Duration = Duration::from_secs(30);

/// A repository built once per test, in its own temporary folder.
fn large() -> tempfile::TempDir {
  let directory = tempfile::tempdir().unwrap();
  build(directory.path());
  directory
}

/// Writes `FILES` files and `COMMITS` commits that each touch `hot.txt` and one more file.
fn build(dir: &Path) {
  let repository = git2::Repository::init_opts(dir, git2::RepositoryInitOptions::new().initial_head("main").unwrap()).unwrap();
  // The commit made through the `git` program needs an identity; a CI runner has no global one, so the test repository carries its own.
  let mut config = repository.config().unwrap();
  config.set_str("user.name", "Ada").unwrap();
  config.set_str("user.email", "ada@example.com").unwrap();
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

#[test]
fn hundreds_of_branches_are_listed_and_the_current_one_is_named() {
  let directory = large();
  let dir = directory.path();
  let repository = git2::Repository::open(dir).unwrap();
  let head = repository.head().unwrap().peel_to_commit().unwrap();
  for index in 0..500 {
    repository.branch(&format!("feature/topic-{index:03}"), &head, false).unwrap();
  }
  let started = Instant::now();
  let listed = branches(dir).unwrap();
  assert!(started.elapsed() < LIMIT, "listing branches took {:?}", started.elapsed());
  assert_eq!(listed.len(), 501);
  assert!(listed.contains(&"main".to_owned()) && listed.contains(&"feature/topic-499".to_owned()));
  assert_eq!(summary(dir).unwrap().branch, "main");
}

#[test]
fn a_thousand_changed_files_are_all_reported_and_a_few_can_be_committed() {
  let directory = large();
  let dir = directory.path();
  // A thousand tracked files change and a hundred new ones appear.
  for index in 0..1_000 {
    fs::write(dir.join(format!("module_{:02}", index % 50)).join(format!("file_{index}.txt")), format!("edited {index}\n")).unwrap();
  }
  for index in 0..100 {
    fs::write(dir.join(format!("fresh_{index}.txt")), "new\n").unwrap();
  }
  let started = Instant::now();
  let wide = summary(dir).unwrap();
  assert!(started.elapsed() < LIMIT, "status took {:?}", started.elapsed());
  assert_eq!(wide.changed(), 1_100);
  // Committing three of them leaves every other change alone.
  let chosen: Vec<std::path::PathBuf> = ["fresh_0.txt", "fresh_1.txt", "module_00/file_0.txt"].iter().map(std::path::PathBuf::from).collect();
  let started = Instant::now();
  commit(dir, &chosen, "three files", "").unwrap();
  assert!(started.elapsed() < LIMIT, "commit took {:?}", started.elapsed());
  assert_eq!(summary(dir).unwrap().changed(), 1_097);
}

#[test]
fn a_search_of_three_hundred_commits_finds_exactly_the_matching_one() {
  let directory = large();
  let started = Instant::now();
  let found = search_commits(directory.path(), "commit 150", SearchKind::Message).unwrap();
  assert!(started.elapsed() < LIMIT, "search took {:?}", started.elapsed());
  // "commit 150" is a substring of the message of that commit only: "commit 1500" does not exist.
  assert_eq!(found.iter().map(|found| found.summary.as_str()).collect::<Vec<_>>(), ["commit 150"]);
}
