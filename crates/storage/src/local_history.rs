//! Keeps the versions of a file that saving replaced, so an earlier one can be read back. Only the newest few are kept, in
//! private files of the profile; large files and files that look like they hold credentials are never copied.

use sha2::{Digest as _, Sha256};
use std::{
  fs::{self, DirBuilder},
  io,
  path::{Path, PathBuf},
  time::{SystemTime, UNIX_EPOCH},
};

/// How many versions of one file are kept.
pub const KEPT_VERSIONS: usize = 20;

/// Files larger than this are not copied.
pub const LARGEST_VERSIONED: u64 = 1024 * 1024;

/// How many files have a history at once; the one saved longest ago is dropped first.
const KEPT_FILES: usize = 500;

/// One earlier version.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Version {
  /// When it was replaced, in milliseconds since 1970. It identifies the version.
  pub saved_at: u128,
  /// Its size in bytes.
  pub size: u64,
}

/// The history of one profile.
#[derive(Clone, Debug)]
pub struct LocalHistory(PathBuf);

// Recording, listing and reading versions.
impl LocalHistory {
  /// Keep the history in the profile's directory.
  pub fn new(profile_dir: &Path) -> Self {
    Self(profile_dir.join("local-history"))
  }

  /// The folder of one file. The path is hashed, so the history never repeats the project's layout or names.
  fn folder(&self, path: &Path) -> PathBuf {
    let name: String = Sha256::digest(path.as_os_str().as_encoded_bytes()).iter().map(|byte| format!("{byte:02x}")).collect();
    self.0.join(name)
  }

  /// Copy what `path` holds now, before it is replaced. A missing, large or sensitive file, and one equal to the newest
  /// version, adds nothing.
  pub fn record(&self, path: &Path) -> io::Result<()> {
    if ws_activity::is_sensitive_file(&path.to_string_lossy()) {
      return Ok(());
    }
    let contents = match fs::metadata(path) {
      Ok(metadata) if metadata.is_file() && metadata.len() <= LARGEST_VERSIONED => fs::read(path)?,
      Ok(_) => return Ok(()),
      Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
      Err(error) => return Err(error),
    };
    let versions = self.versions(path)?;
    if let Some(newest) = versions.first() {
      if self.read(path, newest.saved_at).is_ok_and(|kept| kept == contents) {
        return Ok(());
      }
    }
    let folder = self.folder(path);
    let is_new = !folder.exists();
    let mut directory = DirBuilder::new();
    directory.recursive(true);
    #[cfg(unix)]
    {
      use std::os::unix::fs::DirBuilderExt as _;

      directory.mode(0o700);
    }
    directory.create(&folder)?;
    // Two saves in the same millisecond must not overwrite each other.
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis());
    let saved_at = versions.first().map_or(now, |newest| now.max(newest.saved_at + 1));
    crate::write_private(&folder.join(saved_at.to_string()), &contents)?;
    for old in versions.iter().skip(KEPT_VERSIONS - 1) {
      fs::remove_file(folder.join(old.saved_at.to_string()))?;
    }
    if is_new {
      self.prune_files()?;
    }
    Ok(())
  }

  /// The versions of a file, newest first.
  pub fn versions(&self, path: &Path) -> io::Result<Vec<Version>> {
    let entries = match fs::read_dir(self.folder(path)) {
      Ok(entries) => entries,
      Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
      Err(error) => return Err(error),
    };
    let mut versions: Vec<Version> = entries
      .flatten()
      .filter_map(|entry| Some(Version { saved_at: entry.file_name().to_str()?.parse().ok()?, size: entry.metadata().ok()?.len() }))
      .collect();
    versions.sort_by_key(|version| std::cmp::Reverse(version.saved_at));
    Ok(versions)
  }

  /// The contents of one version.
  pub fn read(&self, path: &Path, saved_at: u128) -> io::Result<Vec<u8>> {
    fs::read(self.folder(path).join(saved_at.to_string()))
  }

  /// Drop the histories that have not been added to for the longest time, beyond [`KEPT_FILES`].
  fn prune_files(&self) -> io::Result<()> {
    let mut folders: Vec<(SystemTime, PathBuf)> =
      fs::read_dir(&self.0)?.flatten().filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path()))).collect();
    if folders.len() <= KEPT_FILES {
      return Ok(());
    }
    folders.sort();
    for (_, folder) in folders.iter().take(folders.len() - KEPT_FILES) {
      fs::remove_dir_all(folder)?;
    }
    Ok(())
  }
}
