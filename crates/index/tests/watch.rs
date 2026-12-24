//! Checks that the index kept current from events equals a full walk, and that events about ignored files report nothing.

use std::{fs, path::Path, time::Duration};
use ws_index::{Batch, ProjectIndex, ProjectWatcher};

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
  assert!(watcher.apply(batch(&root, &["src/a.rs", "src/b.rs"])));
  assert_eq!(*watcher.index(), ProjectIndex::scan(&root));

  fs::create_dir_all(root.join("src/deep/deeper")).unwrap();
  fs::write(root.join("src/deep/deeper/c.rs"), "c").unwrap();
  fs::rename(root.join("src/b.rs"), root.join("src/renamed.rs")).unwrap();
  assert!(watcher.apply(batch(&root, &["src/deep", "src/deep/deeper/c.rs", "src/b.rs", "src/renamed.rs"])));
  assert_eq!(*watcher.index(), ProjectIndex::scan(&root));

  fs::rename(root.join("src"), root.join("lib")).unwrap();
  assert!(watcher.apply(batch(&root, &["src", "lib"])));
  assert_eq!(*watcher.index(), ProjectIndex::scan(&root));
}

#[test]
fn ignored_output_and_git_noise_change_nothing() {
  let (_directory, root, mut watcher) = watched();
  fs::write(root.join("target/out.o"), "x").unwrap();
  assert!(!watcher.apply(batch(&root, &["target/out.o", ".git/objects/ab/cd", ".git/index.lock"])));
  assert!(watcher.apply(batch(&root, &[".git/HEAD"])), "the repository changed");
}

#[test]
fn dropped_events_and_new_ignore_rules_walk_the_whole_tree() {
  let (_directory, root, mut watcher) = watched();
  fs::write(root.join("src/unreported.rs"), "u").unwrap();
  assert!(watcher.apply(Batch { rescan: true, ..Batch::default() }));
  assert_eq!(*watcher.index(), ProjectIndex::scan(&root));
  fs::write(root.join(".gitignore"), "/target/\nunreported.rs\n").unwrap();
  assert!(watcher.apply(batch(&root, &[".gitignore"])));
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
  assert!(!watcher.apply(batch(&root, &["target/out.o"])));
  // A full walk would find this file and report a change.
  fs::write(root.join("src/unreported.rs"), "u").unwrap();
  fs::write(root.join("target/.gitignore"), "*\n").unwrap();
  assert!(!watcher.apply(batch(&root, &["target/.gitignore", "target/debug/app"])));
}
