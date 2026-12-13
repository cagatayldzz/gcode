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
