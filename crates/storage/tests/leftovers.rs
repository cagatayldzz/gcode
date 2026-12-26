//! What the cleanup of the data folder may remove, and what it must leave.

use std::fs;
use ws_storage::Leftover;

#[test]
fn removing_leftovers_takes_only_their_own_kind() {
  let data = tempfile::tempdir().unwrap();
  let data = data.path();
  for file in ["simulator/downloads/jdk.tar.gz", "simulator/android-setup.command", "thumbnails/aa/small.png", "logs/crash-1.log", "logs/other.log"] {
    fs::create_dir_all(data.join(file).parent().unwrap()).unwrap();
    fs::write(data.join(file), "x").unwrap();
  }
  for kind in [Leftover::SetupDownloads, Leftover::Previews, Leftover::CrashReports] {
    kind.remove(data).unwrap();
    assert!(kind.find(data).is_empty());
  }
  assert!(data.join("simulator/android-setup.command").exists());
  assert!(data.join("logs/other.log").exists());
  assert!(!data.join("thumbnails/aa").exists());
}
