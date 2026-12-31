//! Times the repository reads the interface repeats, on a generated repository. Ignored by default, since it only prints numbers:
//! `cargo test -p ws-git --test status_timing -- --ignored --nocapture`.

use std::{fs, path::Path, time::Instant};

/// How many tracked files the measured repository holds.
const FILES: usize = 20_000;

/// How many commits lie behind the checked-out one, so that history reads have something to walk.
const COMMITS: usize = 200;

/// How many times each read is timed; the median is printed.
const ROUNDS: usize = 7;

/// Writes the tracked files and the history.
fn build(dir: &Path) {
  let repository = git2::Repository::init_opts(dir, git2::RepositoryInitOptions::new().initial_head("main").unwrap()).unwrap();
  for index in 0..FILES {
    let folder = dir.join(format!("module_{:03}", index % 200));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(format!("file_{index}.txt")), format!("file {index}\n")).unwrap();
  }
  let signature = git2::Signature::now("Ada", "ada@example.com").unwrap();
  let mut index = repository.index().unwrap();
  index.add_all(["*"], git2::IndexAddOption::DEFAULT, None).unwrap();
  index.write().unwrap();
  let tree = repository.find_tree(index.write_tree().unwrap()).unwrap();
  let mut parent: Option<git2::Commit> = None;
  for number in 0..COMMITS {
    let parents: Vec<&git2::Commit> = parent.iter().collect();
    let id = repository.commit(Some("HEAD"), &signature, &signature, &format!("commit {number}"), &tree, &parents).unwrap();
    parent = Some(repository.find_commit(id).unwrap());
  }
}

/// Prints the median time of `read`.
fn time<T>(name: &str, mut read: impl FnMut() -> T) {
  let mut times: Vec<_> = (0..ROUNDS)
    .map(|_| {
      let start = Instant::now();
      std::hint::black_box(read());
      start.elapsed()
    })
    .collect();
  times.sort_unstable();
  println!("{name:<24} {:>9.2} ms", times[ROUNDS / 2].as_secs_f64() * 1000.);
}

/// Times every read on a clean tree and again with edited and new files.
#[test]
#[ignore = "prints timings; run by hand"]
fn repeated_reads_of_a_large_repository() {
  let directory = tempfile::tempdir().unwrap();
  let root = directory.path();
  build(root);
  for state in ["clean", "changed"] {
    if state == "changed" {
      for index in 0..50 {
        fs::write(root.join(format!("module_{:03}/file_{index}.txt", index % 200)), "edited\n").unwrap();
        fs::write(root.join(format!("new_{index}.txt")), "new\n").unwrap();
      }
    }
    println!("-- {state}, {FILES} files, {COMMITS} commits");
    time("summary", || ws_git::summary(root));
    time("quick_status", || ws_git::quick_status(root));
    time("line_counts", || ws_git::line_counts(root));
    time("history_stamp", || ws_git::history_stamp(root));
    time("checked_out_branch", || ws_git::checked_out_branch(root));
  }
}
