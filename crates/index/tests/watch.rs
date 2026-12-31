//! Checks that the index kept current from events equals a full walk, and that events about ignored files report nothing.

use std::{fs, path::Path, time::Duration};
use ws_index::{Batch, ProjectIndex, ProjectWatcher, Touched};

/// A project with an ignored folder, watched.
fn watched() -> (tempfile::TempDir, std::path::PathBuf, ProjectWatcher) {
  let directory = tempfile::tempdir().unwrap();
  let root = directory.path().canonicalize().unwrap().join("project");
  fs::create_dir_all(root.join("src")).unwrap();
  fs::create_dir_all(root.join("target")).unwrap();
  fs::write(root.join(".gitignore"), "/target/\n").unwrap();
  fs::write(root.join("src/a.rs"), "a").unwrap();
  let watcher = ProjectWatcher::start(&directory.path().join("cache"), &root).unwrap();
  (directory, root, watcher)
}

/// A batch that names paths below the project.
fn batch(root: &Path, paths: &[&str]) -> Batch {
  Batch { paths: paths.iter().map(|path| root.join(path)).collect(), rescan: false }
}

#[test]
fn edits_renames_and_new_folders_match_a_full_walk() {
  let (_directory, root, mut watcher) = watched();
  fs::write(root.join("src/a.rs"), "longer").unwrap();
  fs::write(root.join("src/b.rs"), "b").unwrap();
  assert_eq!(watcher.apply(batch(&root, &["src/a.rs", "src/b.rs"])), Touched::Repository);
  assert_eq!(*watcher.index(), ProjectIndex::scan(&root));

  fs::create_dir_all(root.join("src/deep/deeper")).unwrap();
  fs::write(root.join("src/deep/deeper/c.rs"), "c").unwrap();
  fs::rename(root.join("src/b.rs"), root.join("src/renamed.rs")).unwrap();
  assert_eq!(watcher.apply(batch(&root, &["src/deep", "src/deep/deeper/c.rs", "src/b.rs", "src/renamed.rs"])), Touched::Repository);
  assert_eq!(*watcher.index(), ProjectIndex::scan(&root));

  fs::rename(root.join("src"), root.join("lib")).unwrap();
  assert_eq!(watcher.apply(batch(&root, &["src", "lib"])), Touched::Repository);
  assert_eq!(*watcher.index(), ProjectIndex::scan(&root));
}

#[test]
fn ignored_output_and_git_noise_change_nothing() {
  let (_directory, root, mut watcher) = watched();
  fs::write(root.join("target/out.o"), "x").unwrap();
  assert_eq!(watcher.apply(batch(&root, &[".git/objects/ab/cd", ".git/index.lock"])), Touched::Nothing);
  // The first event below an ignored folder is how it is found to be ignored; it can only concern the folder tree.
  assert_eq!(watcher.apply(batch(&root, &["target/out.o"])), Touched::Tree);
  assert_eq!(watcher.apply(batch(&root, &["target/out.o"])), Touched::Nothing);
  assert_eq!(watcher.apply(batch(&root, &[".git/HEAD"])), Touched::Repository, "the repository changed");
}

#[test]
fn dropped_events_and_new_ignore_rules_walk_the_whole_tree() {
  let (_directory, root, mut watcher) = watched();
  fs::write(root.join("src/unreported.rs"), "u").unwrap();
  assert_eq!(watcher.apply(Batch { rescan: true, ..Batch::default() }), Touched::Repository);
  assert_eq!(*watcher.index(), ProjectIndex::scan(&root));
  fs::write(root.join(".gitignore"), "/target/\nunreported.rs\n").unwrap();
  assert_eq!(watcher.apply(batch(&root, &[".gitignore"])), Touched::Repository);
  assert_eq!(*watcher.index(), ProjectIndex::scan(&root));
}

#[test]
fn events_from_the_system_arrive() {
  let (_directory, root, mut watcher) = watched();
  for round in 0..20 {
    fs::write(root.join("src/quick.rs"), "x".repeat(round + 1)).unwrap();
  }
  for _ in 0..100 {
    std::thread::sleep(Duration::from_millis(100));
    watcher.drain();
    if watcher.index().paths().any(|path| path.ends_with("quick.rs")) {
      return;
    }
  }
  panic!("no event reached the watcher");
}

#[test]
fn ignore_files_written_by_a_build_do_not_walk_the_tree() {
  let (_directory, root, mut watcher) = watched();
  assert_eq!(watcher.apply(batch(&root, &["target/out.o"])), Touched::Tree);
  // A full walk would find this file and report a change.
  fs::write(root.join("src/unreported.rs"), "u").unwrap();
  fs::write(root.join("target/.gitignore"), "*\n").unwrap();
  assert_eq!(watcher.apply(batch(&root, &["target/.gitignore", "target/debug/app"])), Touched::Nothing);
}

#[test]
fn folders_and_ignored_files_change_only_the_tree() {
  let (_directory, root, mut watcher) = watched();
  fs::write(root.join(".gitignore"), "/target/\n*.log\n").unwrap();
  assert_eq!(watcher.apply(batch(&root, &[".gitignore"])), Touched::Repository);
  fs::create_dir(root.join("src/empty")).unwrap();
  assert_eq!(watcher.apply(batch(&root, &["src/empty"])), Touched::Tree);
  fs::write(root.join("src/build.log"), "log").unwrap();
  assert_eq!(watcher.apply(batch(&root, &["src/build.log"])), Touched::Tree);
  fs::remove_dir(root.join("src/empty")).unwrap();
  assert_eq!(watcher.apply(batch(&root, &["src/empty"])), Touched::Tree);
}

#[test]
fn an_event_for_a_listed_file_reads_the_status_even_when_its_size_and_time_stayed() {
  let (_directory, root, mut watcher) = watched();
  // A permission change, for one, is reported for the file but changes neither.
  assert_eq!(watcher.apply(batch(&root, &["src/a.rs"])), Touched::Repository);
}

#[test]
fn edits_removals_and_conflict_state_are_reported() {
  let (_directory, root, mut watcher) = watched();
  fs::remove_file(root.join("src/a.rs")).unwrap();
  assert_eq!(watcher.apply(batch(&root, &["src/a.rs"])), Touched::Repository);
  for state in [".git/index", ".git/MERGE_HEAD", ".git/refs/heads/main", ".git/packed-refs"] {
    assert_eq!(watcher.apply(batch(&root, &[state])), Touched::Repository, "{state}");
  }
}

/// Waits for the system's events until a look reports `expected`.
fn wait_for(watcher: &mut ProjectWatcher, expected: Touched) -> bool {
  (0..100).any(|_| {
    std::thread::sleep(Duration::from_millis(100));
    watcher.drain() == expected
  })
}

#[test]
fn a_commit_made_by_another_program_asks_for_the_status() {
  let directory = tempfile::tempdir().unwrap();
  let root = directory.path().canonicalize().unwrap().join("project");
  fs::create_dir_all(&root).unwrap();
  let git = |arguments: &[&str]| {
    let done = std::process::Command::new("git")
      .arg("-C")
      .arg(&root)
      .args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"])
      .args(arguments)
      .output()
      .unwrap();
    assert!(done.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&done.stderr));
  };
  git(&["init", "--initial-branch=main"]);
  fs::write(root.join("a.txt"), "a").unwrap();
  let mut watcher = ProjectWatcher::start(&directory.path().join("cache"), &root).unwrap();
  // Staging and committing touch no file of the working tree, only Git's own.
  std::thread::sleep(Duration::from_millis(500));
  watcher.drain();
  git(&["add", "a.txt"]);
  git(&["commit", "-m", "first"]);
  assert!(wait_for(&mut watcher, Touched::Repository));
}
