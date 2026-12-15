//! Checks the bounds of the local file history and what it refuses to copy.

use std::fs;
use ws_storage::{LocalHistory, KEPT_VERSIONS, LARGEST_VERSIONED};

#[test]
fn replaced_versions_are_kept_newest_first_and_bounded() {
  let dir = tempfile::tempdir().unwrap();
  let history = LocalHistory::new(dir.path());
  let file = dir.path().join("a.rs");
  // A file that does not exist yet has nothing to keep.
  history.record(&file).unwrap();
  assert!(history.versions(&file).unwrap().is_empty());
  for number in 0..KEPT_VERSIONS + 5 {
    fs::write(&file, number.to_string()).unwrap();
    history.record(&file).unwrap();
    // Unchanged contents add nothing.
    history.record(&file).unwrap();
  }
  let versions = history.versions(&file).unwrap();
  assert_eq!(versions.len(), KEPT_VERSIONS);
  assert_eq!(history.read(&file, versions[0].saved_at).unwrap(), (KEPT_VERSIONS + 4).to_string().into_bytes());
  assert_eq!(history.read(&file, versions[KEPT_VERSIONS - 1].saved_at).unwrap(), b"5");
  // An outside change is kept like any other when the next save records it.
  fs::write(&file, "changed elsewhere").unwrap();
  history.record(&file).unwrap();
  assert_eq!(history.read(&file, history.versions(&file).unwrap()[0].saved_at).unwrap(), b"changed elsewhere");
}

#[test]
fn large_and_sensitive_files_are_not_copied() {
  let dir = tempfile::tempdir().unwrap();
  let history = LocalHistory::new(dir.path());
  for (name, contents) in [(".env", vec![b'a'; 4]), ("big.bin", vec![0; LARGEST_VERSIONED as usize + 1])] {
    let file = dir.path().join(name);
    fs::write(&file, contents).unwrap();
    history.record(&file).unwrap();
    assert!(history.versions(&file).unwrap().is_empty(), "{name}");
  }
}

#[cfg(unix)]
#[test]
fn versions_are_private_to_the_user() {
  use std::os::unix::fs::PermissionsExt as _;
  let dir = tempfile::tempdir().unwrap();
  let history = LocalHistory::new(dir.path());
  let file = dir.path().join("a.txt");
  fs::write(&file, "x").unwrap();
  history.record(&file).unwrap();
  let folder = fs::read_dir(dir.path().join("local-history")).unwrap().next().unwrap().unwrap().path();
  assert_eq!(fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
  let version = fs::read_dir(folder).unwrap().next().unwrap().unwrap();
  assert_eq!(version.metadata().unwrap().permissions().mode() & 0o777, 0o600);
}
