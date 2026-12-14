//! Checks atomic file updates, concurrent writes, symlinks, and preservation of file permissions.

use ws_storage::{read_json, write_atomic, write_json, ProjectList};

fn temp_dir(name: &str) -> std::path::PathBuf {
  let dir = std::env::temp_dir().join(format!("ws-files-{name}-{}", std::process::id()));
  let _ = std::fs::remove_dir_all(&dir);
  std::fs::create_dir_all(&dir).unwrap();
  dir
}

#[test]
fn an_atomic_write_replaces_the_file_and_leaves_no_temporary_file() {
  let dir = temp_dir("atomic");
  let file = dir.join("a.txt");
  write_atomic(&file, b"first").unwrap();
  write_atomic(&file, b"second").unwrap();
  assert_eq!(std::fs::read_to_string(&file).unwrap(), "second");
  assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
  std::fs::remove_dir_all(dir).unwrap();
}

// Exercise Unix filesystem behavior without requiring Windows symlink privileges or Unix mode bits.
#[cfg(unix)]
#[test]
fn an_atomic_write_leaves_an_existing_temporary_sibling_untouched() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("data.txt");
  let sibling = dir.path().join("data.txt.tmp");
  let other = dir.path().join("other.txt");
  std::fs::write(&other, b"unrelated").unwrap();
  std::os::unix::fs::symlink(&other, &sibling).unwrap();

  write_atomic(&file, b"saved").unwrap();

  assert_eq!(std::fs::read(&file).unwrap(), b"saved");
  assert_eq!(std::fs::read_link(&sibling).unwrap(), other);
  assert_eq!(std::fs::read(&other).unwrap(), b"unrelated");
}

#[test]
fn concurrent_atomic_writes_leave_one_complete_file() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("data.txt");
  let barrier = std::sync::Barrier::new(8);

  std::thread::scope(|scope| {
    for byte in 0..8 {
      let file = &file;
      let barrier = &barrier;
      scope.spawn(move || {
        let contents = vec![byte; 65536];
        barrier.wait();
        write_atomic(file, &contents).unwrap();
      });
    }
  });

  let contents = std::fs::read(&file).unwrap();
  assert_eq!(contents.len(), 65536);
  assert!(contents[0] < 8);
  assert!(contents.iter().all(|byte| *byte == contents[0]));
  assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

// Exercise Unix filesystem behavior without requiring Windows symlink privileges or Unix mode bits.
#[cfg(unix)]
#[test]
fn an_atomic_write_keeps_the_permissions_of_the_file() {
  use std::os::unix::fs::PermissionsExt;
  let dir = temp_dir("mode");
  let file = dir.join("script.sh");
  std::fs::write(&file, "old").unwrap();
  std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o750)).unwrap();
  write_atomic(&file, b"new").unwrap();
  assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o750);
  std::fs::remove_dir_all(dir).unwrap();
}

// Exercise Unix filesystem behavior without requiring Windows symlink privileges or Unix mode bits.
#[cfg(unix)]
#[test]
fn an_atomic_write_keeps_a_symbolic_link_a_link() {
  let dir = temp_dir("link");
  let real = dir.join("real.txt");
  let link = dir.join("link.txt");
  std::fs::write(&real, "old").unwrap();
  std::os::unix::fs::symlink(&real, &link).unwrap();
  write_atomic(&link, b"new").unwrap();
  assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
  assert_eq!(std::fs::read_to_string(&real).unwrap(), "new");
  std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_json_write_keeps_the_previous_file_as_a_backup() {
  let dir = temp_dir("backup");
  let file = dir.join("data.json");
  write_json(&file, &serde_json::json!({ "n": 1 })).unwrap();
  write_json(&file, &serde_json::json!({ "n": 2 })).unwrap();
  assert_eq!(read_json(&file).unwrap()["n"], 2);
  assert_eq!(read_json(&dir.join("data.json.bak")).unwrap()["n"], 1);
  std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_corrupt_json_file_is_set_aside_and_the_backup_is_read() {
  let dir = temp_dir("corrupt");
  let file = dir.join("data.json");
  write_json(&file, &serde_json::json!({ "n": 1 })).unwrap();
  write_json(&file, &serde_json::json!({ "n": 2 })).unwrap();
  std::fs::write(&file, "{ broken").unwrap();
  assert_eq!(read_json(&file).unwrap()["n"], 1);
  assert_eq!(std::fs::read_to_string(dir.join("data.json.corrupt")).unwrap(), "{ broken");
  std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_corrupt_project_list_without_a_backup_loads_empty() {
  let dir = temp_dir("projects");
  let file = dir.join("projects.json");
  std::fs::write(&file, "not json").unwrap();
  assert!(ProjectList::load(&file).projects.is_empty());
  assert!(dir.join("projects.json.corrupt").exists());
  std::fs::remove_dir_all(dir).unwrap();
}

// A private write creates the file owner-only and narrows the mode of an earlier, wider copy.
#[cfg(unix)]
#[test]
fn a_private_write_is_owner_only_and_narrows_an_older_copy() {
  use std::os::unix::fs::PermissionsExt as _;
  let dir = temp_dir("private");
  let file = dir.join("secret.json");
  ws_storage::write_private(&file, b"one").unwrap();
  assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
  std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
  ws_storage::write_private(&file, b"two").unwrap();
  assert_eq!(std::fs::read_to_string(&file).unwrap(), "two");
  assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
  assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
  std::fs::remove_dir_all(dir).unwrap();
}

/// Creating a new file never writes through a symbolic link, whether or not the link points at something.
#[cfg(unix)]
#[test]
fn a_new_file_never_goes_through_a_symbolic_link() {
  let directory = tempfile::tempdir().unwrap();
  let existing = directory.path().join("existing");
  std::fs::write(&existing, "keep").unwrap();
  for (name, target) in [("to-file", existing.clone()), ("dangling", directory.path().join("missing"))] {
    let link = directory.path().join(name);
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert!(ws_storage::write_new(&link, b"planted").is_err());
  }
  assert_eq!(std::fs::read_to_string(&existing).unwrap(), "keep");
  assert!(!directory.path().join("missing").exists());
  // A private write through a dangling link is refused instead of creating the place it points at.
  assert!(ws_storage::write_private(&directory.path().join("dangling"), b"secret").is_err());
  assert!(!directory.path().join("missing").exists());
}

/// While many threads save the same file, a reader only ever sees one whole version, and no temporary file is left.
#[test]
fn concurrent_saves_are_never_seen_half_written() {
  use std::sync::atomic::{AtomicBool, Ordering};

  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("state");
  let version = |byte: u8| vec![byte; 256 * 1024];
  ws_storage::write_atomic(&path, &version(b'a')).unwrap();
  let done = AtomicBool::new(false);
  std::thread::scope(|scope| {
    let reader = scope.spawn(|| {
      while !done.load(Ordering::Relaxed) {
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.len() == 256 * 1024 && bytes.iter().all(|byte| *byte == bytes[0]), "a torn file was read");
      }
    });
    let writers: Vec<_> = (b'a'..=b'f')
      .map(|byte| {
        let (path, bytes) = (&path, version(byte));
        scope.spawn(move || (0..10).for_each(|_| ws_storage::write_atomic(path, &bytes).unwrap()))
      })
      .collect();
    let results: Vec<_> = writers.into_iter().map(|writer| writer.join()).collect();
    done.store(true, Ordering::Relaxed);
    reader.join().unwrap();
    results.into_iter().for_each(|result| result.unwrap());
  });
  assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
}

/// A save against a version that another writer has since replaced is refused, also when the content has the same length.
#[test]
fn a_stale_save_loses_to_the_newer_one() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("document");
  std::fs::write(&path, "first").unwrap();
  let opened = ws_storage::FileVersion::read(&path).unwrap();
  std::fs::write(&path, "other").unwrap();
  assert!(!ws_storage::write_if_current(&path, b"stale", opened.as_ref()).unwrap());
  assert_eq!(std::fs::read_to_string(&path).unwrap(), "other");
  // A file that was deleted meanwhile is not silently recreated either.
  std::fs::remove_file(&path).unwrap();
  assert!(!ws_storage::write_if_current(&path, b"stale", opened.as_ref()).unwrap());
  assert!(!path.exists());
}
