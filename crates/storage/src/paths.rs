//! Resolves the application data directory and migrates files left by an earlier product name.

use std::{
  path::{Path, PathBuf},
  sync::OnceLock,
};

/// The application data directory (`<prefix>_DATA_DIR` overrides it, mainly for tests).
pub fn data_dir() -> PathBuf {
  if let Some(dir) = ws_product::env_var("DATA_DIR") {
    return PathBuf::from(dir);
  }
  // A portable copy keeps everything it stores beside itself.
  if let Some(dir) = portable() {
    return dir.clone();
  }
  application_support().join(ws_product::NAME)
}

/// The data folder of a portable copy: `data` beside the executable, when it is there. The Windows archive ships one; a copy
/// without it keeps its data in the user's profile.
pub fn portable_data_dir(executable: &Path) -> Option<PathBuf> {
  let folder = executable.parent()?.join("data");
  folder.is_dir().then_some(folder)
}

/// The portable data folder of this process, on Windows only. Looked up once, so that the data cannot move while the app runs.
fn portable() -> Option<&'static PathBuf> {
  static PORTABLE: OnceLock<Option<PathBuf>> = OnceLock::new();
  PORTABLE.get_or_init(|| if cfg!(windows) { std::env::current_exe().ok().and_then(|exe| portable_data_dir(&exe)) } else { None }).as_ref()
}

/// Makes `folder` readable by the user alone, creating it when it is missing. Nothing inside can be reached by another user then,
/// whatever its own permissions are: conversations and terminal history can hold anything.
pub fn make_private(folder: &std::path::Path) -> std::io::Result<()> {
  std::fs::create_dir_all(folder)?;
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
  }
  Ok(())
}

/// Resolve the platform application-support location used for product data.
fn application_support() -> PathBuf {
  // Windows has a folder of its own for this, and no `HOME` as a rule.
  if cfg!(windows) {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
      return PathBuf::from(local);
    }
  }
  home_application_support()
}

/// The folder under the home directory in the macOS layout. Windows builds kept their data here too, below the temporary directory
/// when `HOME` was unset.
fn home_application_support() -> PathBuf {
  let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
  home.join("Library").join("Application Support")
}

/// Moves a data folder from an earlier place or product name to the current one, once: when the current folder does not exist
/// yet and an old one does. Does nothing when the folder was named by the environment or the copy is portable. Returns whether it
/// moved anything.
pub fn migrate_legacy_data_dir() -> std::io::Result<bool> {
  // A portable copy never takes over the data of the computer it happens to run on.
  if ws_product::env_var("DATA_DIR").is_some() || portable().is_some() {
    return Ok(false);
  }
  let current = application_support().join(ws_product::NAME);
  let mut earlier = vec![application_support().join(ws_product::LEGACY_NAME)];
  // On Windows the data was in the macOS layout before; the temporary directory it usually sat in can be cleared at any time.
  if cfg!(windows) {
    earlier.extend([ws_product::NAME, ws_product::LEGACY_NAME].map(|name| home_application_support().join(name)));
  }
  for old in earlier {
    // A case-insensitive file system sees both names as one folder: there is nothing to move.
    let same = old.exists() && current.exists() && std::fs::canonicalize(&old)? == std::fs::canonicalize(&current)?;
    if !same && !current.exists() && old.is_dir() {
      std::fs::rename(old, &current)?;
      return Ok(true);
    }
  }
  Ok(false)
}

/// Where the project indexes are kept (`index/` in the data directory). They are caches: deleting the folder only costs a new walk
/// of each project.
pub fn index_dir() -> PathBuf {
  data_dir().join("index")
}
