//! The data directory is closed to other users.

/// A missing folder is made, and one that was open to others is closed.
#[cfg(unix)]
#[test]
fn a_private_folder_is_readable_by_its_owner_alone() {
  use std::{fs, os::unix::fs::PermissionsExt as _};
  let directory = tempfile::tempdir().unwrap();
  let folder = directory.path().join("data");
  for _ in 0..2 {
    ws_storage::make_private(&folder).unwrap();
    assert_eq!(fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
  }
}
