//! Persists unsaved editor drafts with the disk versions needed for safe recovery.

use crate::{files::temporary_for, FileVersion};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::{
  ffi::OsString,
  fs::{self, DirBuilder, File},
  io::{self, Write as _},
  path::{Path, PathBuf},
};

/// Unsaved text and the disk version it was edited from.
#[derive(Debug, Deserialize, Serialize)]
pub struct Draft {
  /// Recover the original target path from the stored draft record.
  path: Vec<u8>,
  pub text: String,
  pub base: Option<FileVersion>,
}

impl Draft {
  /// Capture unsaved text together with the disk version it was edited from.
  pub fn new(path: &Path, text: String, base: Option<FileVersion>) -> Self {
    Self { path: encode_path(path), text, base }
  }

  /// Recover the original target path from the stored draft record.
  pub fn path(&self) -> PathBuf {
    // Malformed records decode to an empty path and are rejected by the journal's absolute path check.
    decode_path(&self.path).unwrap_or_default()
  }
}

/// Independent, atomic snapshots in one profile's private directory.
pub struct RecoveryJournal(PathBuf);

impl RecoveryJournal {
  /// Point the journal at the recovery directory for one profile.
  pub fn new(profile_dir: &Path) -> Self {
    Self(profile_dir.join("editor-recovery"))
  }

  /// Read recoverable drafts and report how many records could not be decoded.
  pub fn load(&self) -> io::Result<(Vec<Draft>, usize)> {
    let entries = match fs::read_dir(&self.0) {
      Ok(entries) => entries,
      Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok((Vec::new(), 0)),
      Err(error) => return Err(error),
    };
    let mut drafts = Vec::new();
    let mut unreadable = 0;
    for entry in entries {
      let Ok(entry) = entry else {
        unreadable += 1;
        continue;
      };
      let path = entry.path();
      if path.extension().is_none_or(|extension| extension != "json") {
        continue;
      }
      if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
        unreadable += 1;
        continue;
      }
      let draft = File::open(&path).and_then(|file| serde_json::from_reader::<_, Draft>(io::BufReader::new(file)).map_err(io::Error::from));
      match draft {
        Ok(draft) if draft.path().is_absolute() && path == self.entry(&draft.path()) => drafts.push(draft),
        _ => unreadable += 1,
      }
    }
    drafts.sort_by(|left, right| left.path.cmp(&right.path));
    Ok((drafts, unreadable))
  }

  /// Replace the draft entry for this file with the most recent unsaved text.
  pub fn store(&self, draft: &Draft) -> io::Result<()> {
    let mut directory = DirBuilder::new();
    directory.recursive(true);
    // Unix needs an explicit private mode. Windows inherits access from the profile directory.
    #[cfg(unix)]
    {
      use std::os::unix::fs::DirBuilderExt as _;

      directory.mode(0o700);
    }
    directory.create(&self.0)?;
    let path = self.entry(&draft.path());
    let mut temporary = temporary_for(&path, false)?;
    // The encoder emits a long text in many small pieces. Buffering them avoids one system call per piece, which takes
    // seconds for a draft of a few megabytes.
    let mut writer = io::BufWriter::new(&mut temporary);
    serde_json::to_writer(&mut writer, draft)?;
    writer.flush()?;
    drop(writer);
    temporary.as_file().sync_all()?;
    temporary.persist(path).map_err(|error| error.error)?;
    Ok(())
  }

  /// Clear the stored draft when the file no longer needs recovery.
  pub fn remove(&self, path: &Path) -> io::Result<()> {
    match fs::remove_file(self.entry(path)) {
      Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
      result => result,
    }
  }

  /// Derive the journal filename from the original target path.
  fn entry(&self, path: &Path) -> PathBuf {
    // The digest has no hex formatting since sha2 0.11: each byte is written as two lowercase hex digits.
    let name: String = Sha256::digest(encode_path(path)).iter().map(|byte| format!("{byte:02x}")).collect();
    self.0.join(format!("{name}.json"))
  }
}

/// Preserve the original Unix journal representation, including non-UTF-8 paths.
#[cfg(unix)]
fn encode_path(path: &Path) -> Vec<u8> {
  path.as_os_str().as_encoded_bytes().to_vec()
}

/// Reconstruct the original Unix path from its raw bytes.
#[cfg(unix)]
fn decode_path(bytes: &[u8]) -> Option<PathBuf> {
  use std::os::unix::ffi::OsStringExt as _;

  Some(OsString::from_vec(bytes.to_vec()).into())
}

/// Store native Windows path units in little-endian order for lossless recovery.
#[cfg(windows)]
fn encode_path(path: &Path) -> Vec<u8> {
  use std::os::windows::ffi::OsStrExt as _;

  path.as_os_str().encode_wide().flat_map(u16::to_le_bytes).collect()
}

/// Reconstruct Windows paths and reject records with an incomplete code unit.
#[cfg(windows)]
fn decode_path(bytes: &[u8]) -> Option<PathBuf> {
  use std::os::windows::ffi::OsStringExt as _;

  let (units, remainder) = bytes.as_chunks::<2>();
  if !remainder.is_empty() {
    return None;
  }
  let wide: Vec<_> = units.iter().copied().map(u16::from_le_bytes).collect();
  Some(OsString::from_wide(&wide).into())
}
