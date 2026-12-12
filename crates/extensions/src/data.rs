//! The data an extension keeps for one project: a single JSON document in a file of the app's data directory. The extension never
//! sees a path; the app picks the file from the extension and the open project, and keeps writes whole with a rename.

use crate::Host;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
  fs,
  path::{Path, PathBuf},
};

/// The largest document an extension may keep, so that it cannot fill the disk.
pub const MAX_DATA_BYTES: usize = 4 * 1024 * 1024;

/// The file that holds the data of `extension` for `project`, under `root`. The project is named by a hash of its path, so that
/// the file name is plain whatever the path holds.
pub fn data_file(root: &Path, extension: &str, project: &Path) -> PathBuf {
  let digest = Sha256::digest(project.to_string_lossy().as_bytes());
  let key: String = digest.iter().take(12).map(|byte| format!("{byte:02x}")).collect();
  root.join(extension).join(format!("{key}.json"))
}

/// Reads the document in `file`; `None` when nothing was saved there yet.
pub fn read_data(file: &Path) -> Result<Option<Value>, String> {
  let text = match fs::read_to_string(file) {
    Ok(text) => text,
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
    Err(error) => return Err(format!("Could not read the saved data: {error}")),
  };
  serde_json::from_str(&text).map(Some).map_err(|error| format!("The saved data is not readable: {error}"))
}

/// Writes `value` to `file` as a whole: a half-written file is never seen, even when the app stops in the middle.
pub fn write_data(file: &Path, value: &Value) -> Result<(), String> {
  let text = serde_json::to_string(value).map_err(|error| error.to_string())?;
  if text.len() > MAX_DATA_BYTES {
    return Err("There is too much saved data. Delete some before adding more.".into());
  }
  let parent = file.parent().ok_or("The data file has no folder.")?;
  fs::create_dir_all(parent).map_err(|error| format!("Could not save the data: {error}"))?;
  let temporary = file.with_extension("json.tmp");
  fs::write(&temporary, text).and_then(|()| fs::rename(&temporary, file)).map_err(|error| format!("Could not save the data: {error}"))
}

/// Reads the document the extension saved for the open project as `T`; `None` when nothing was saved yet.
pub fn load<T: DeserializeOwned>(host: &dyn Host) -> Result<Option<T>, String> {
  match host.load_data()? {
    Some(value) => serde_json::from_value(value).map(Some).map_err(|error| format!("The saved data is not readable: {error}")),
    None => Ok(None),
  }
}

/// Saves `value` as the document of the extension for the open project.
pub fn save<T: Serialize>(host: &dyn Host, value: &T) -> Result<(), String> {
  host.save_data(serde_json::to_value(value).map_err(|error| error.to_string())?)
}
