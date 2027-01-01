//! The history of designs: versions are kept, joined, read back and removed by age.

use std::{collections::BTreeMap, path::Path, time::Duration};
use ws_storage::{old_design_versions, remove_design_versions, DesignChange, DesignHistory};

/// One picture, as a design carries it.
fn assets() -> BTreeMap<String, String> {
  [("a.png".to_string(), "data:image/png;base64,AA==".to_string())].into_iter().collect()
}

/// Changes from the file each stay, changes by hand in quick succession are one, and a version reads back whole.
#[test]
fn versions_are_kept_and_joined() {
  let data = tempfile::tempdir().expect("a folder");
  let history = DesignHistory::new(data.path());
  let file = Path::new("/project/designs/a.design");
  history.record(file, "one", &assets(), DesignChange::File).expect("kept");
  history.record(file, "one", &assets(), DesignChange::File).expect("kept");
  history.record(file, "two", &assets(), DesignChange::Hand).expect("kept");
  history.record(file, "three", &assets(), DesignChange::Hand).expect("kept");
  let versions = history.versions(file).expect("versions");
  assert_eq!(versions.len(), 2);
  assert_eq!(history.read(file, versions[0]).expect("a version"), ("three".to_string(), assets()));
  assert_eq!(history.read(file, versions[1]).expect("a version").0, "one");
}

/// Only versions older than the age go, and an asset goes with the last version that names it.
#[test]
fn old_versions_are_removed() {
  let data = tempfile::tempdir().expect("a folder");
  let history = DesignHistory::new(data.path());
  let file = Path::new("/project/designs/a.design");
  history.record(file, "one", &assets(), DesignChange::File).expect("kept");
  assert!(old_design_versions(data.path(), Duration::from_secs(60)).is_empty());
  std::thread::sleep(Duration::from_millis(5));
  remove_design_versions(data.path(), Duration::ZERO).expect("removed");
  assert!(history.versions(file).expect("versions").is_empty());
  assert_eq!(std::fs::read_dir(data.path().join("design-history")).map_or(0, Iterator::count), 0);
}
