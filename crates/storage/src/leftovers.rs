//! Files of the data directory that can go without losing anything the user made: each is downloaded or drawn again when it is
//! needed, or only tells about a failure that is over.

use std::{
  fs, io,
  path::{Path, PathBuf},
};

/// A kind of leftover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leftover {
  /// Installers kept by the Android emulator setup, which fetches them again when they are missing.
  SetupDownloads,
  /// Small pictures made from attachments for showing them.
  Previews,
  /// The crash reports in the `logs` folder.
  CrashReports,
}

impl Leftover {
  /// What of this kind is in the data directory `data` now: files and whole folders.
  pub fn find(self, data: &Path) -> Vec<PathBuf> {
    let folder = match self {
      Self::SetupDownloads => data.join("simulator").join("downloads"),
      Self::Previews => data.join("thumbnails"),
      Self::CrashReports => data.join("logs"),
    };
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
      // Other logs share the folder with the crash reports and stay.
      .filter(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        self != Self::CrashReports || (name.starts_with("crash-") && name.ends_with(".log"))
      })
      // Finder's own file is no leftover of the app and would keep the size from reaching zero.
      .filter(|entry| entry.file_name() != ".DS_Store")
      .map(|entry| entry.path())
      .collect()
  }

  /// Removes everything of this kind, going on past a failure and returning the first one.
  pub fn remove(self, data: &Path) -> io::Result<()> {
    let mut failure = Ok(());
    for path in self.find(data) {
      // A link is removed as a link, so nothing outside the data directory is touched.
      let folder = fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_dir());
      let removed = if folder { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };
      failure = failure.and(removed);
    }
    failure
  }
}
