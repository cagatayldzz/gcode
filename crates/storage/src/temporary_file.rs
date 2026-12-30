//! A file the app made for one task, removed once nothing needs it any more.

use std::path::{Path, PathBuf};

/// Owns a temporary file and removes it when dropped, so that no way out of the task that needs it can leave it behind.
pub struct TemporaryFile(PathBuf);

// Creation and access; removal is in `Drop`.
impl TemporaryFile {
  /// Takes over the file at `path`.
  pub fn new(path: PathBuf) -> Self {
    Self(path)
  }

  /// Where the file is.
  pub fn path(&self) -> &Path {
    &self.0
  }
}

// The file goes with its last owner.
impl Drop for TemporaryFile {
  // A file that is already gone needs no removal, and there is nobody to tell about another failure while dropping.
  fn drop(&mut self) {
    let _ = std::fs::remove_file(&self.0);
  }
}
