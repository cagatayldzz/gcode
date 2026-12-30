//! The removal of temporary files.

use ws_storage::TemporaryFile;

/// The file stays while it is owned and goes when its owner is dropped.
#[test]
fn a_temporary_file_is_removed_with_its_owner() {
  let folder = tempfile::tempdir().unwrap();
  let path = folder.path().join("download");
  std::fs::write(&path, "content").unwrap();
  let file = TemporaryFile::new(path.clone());
  assert_eq!(file.path(), path);
  assert!(path.exists());
  drop(file);
  assert!(!path.exists());
}
