//! Skips reading open files again while the file system says nothing happened to them.

use std::{
  collections::HashMap,
  fs::Metadata,
  path::{Path, PathBuf},
  time::SystemTime,
};

/// What the file system says about a file without reading it: when it was last written and how long it is.
type Stamp = (Option<SystemTime>, u64);

/// The files already found to hold the version `V` that their buffer was loaded from, with the stamp they had then.
pub struct SeenFiles<V>(HashMap<PathBuf, (Stamp, V)>);

impl<V> Default for SeenFiles<V> {
  /// Nothing is known, so every file is read once.
  fn default() -> Self {
    Self(HashMap::new())
  }
}

impl<V: Clone + PartialEq> SeenFiles<V> {
  /// Reads `path` with `read` only when it may differ from `known`, the version its buffer holds, and returns what changed.
  /// `metadata` has to be taken before the read, so that a write during the read is found the next time.
  pub fn changed<T>(&mut self, path: &Path, metadata: &Metadata, known: Option<&V>, read: impl FnOnce() -> Option<(T, V)>) -> Option<(T, V)> {
    let stamp = (metadata.modified().ok(), metadata.len());
    // Without a modification time the stamp proves too little, so the file is read.
    if stamp.0.is_some() && self.0.get(path).is_some_and(|(seen, version)| *seen == stamp && Some(version) == known) {
      return None;
    }
    let (contents, version) = read()?;
    if Some(&version) == known {
      self.0.insert(path.to_owned(), (stamp, version));
      return None;
    }
    Some((contents, version))
  }
}
