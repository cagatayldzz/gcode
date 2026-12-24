//! Open files are read again only when the file system says they may have changed.

use std::{cell::Cell, fs, path::Path};
use ws_ui::disk_seen::SeenFiles;

/// One round of the editor's check, counting the reads. The version of a file is its text.
fn check(seen: &mut SeenFiles<String>, path: &Path, known: &str, reads: &Cell<usize>) -> Option<String> {
  let metadata = fs::metadata(path).unwrap();
  let known = known.to_string();
  let read = || {
    reads.set(reads.get() + 1);
    let text = fs::read_to_string(path).unwrap();
    Some(((), text))
  };
  seen.changed(path, &metadata, Some(&known), read).map(|(_, version)| version)
}

#[test]
fn an_unchanged_file_is_not_read_again() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("a.txt");
  fs::write(&path, "one").unwrap();
  let (mut seen, reads) = (SeenFiles::default(), Cell::new(0));
  assert_eq!(check(&mut seen, &path, "one", &reads), None);
  assert_eq!(check(&mut seen, &path, "one", &reads), None);
  assert_eq!(reads.get(), 1);
  fs::write(&path, "three").unwrap();
  assert_eq!(check(&mut seen, &path, "one", &reads).as_deref(), Some("three"));
  // Once the buffer holds the new text the file is read one more time, and then left alone again.
  assert_eq!(check(&mut seen, &path, "three", &reads), None);
  assert_eq!(check(&mut seen, &path, "three", &reads), None);
  assert_eq!(reads.get(), 3);
}
