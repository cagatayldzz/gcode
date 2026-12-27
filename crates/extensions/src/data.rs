//! The data an extension keeps for one project: a single JSON document in a file of the app's data directory. The extension never
//! sees a path; the app picks the file from the extension and the open project, and keeps writes whole with a rename.

use crate::Host;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
  fs,
  path::{Path, PathBuf},
  sync::{Mutex, PoisonError},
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

/// The folder that holds the files `extension` attached to `project`, next to its data file and named like it.
pub fn attachment_dir(root: &Path, extension: &str, project: &Path) -> PathBuf {
  data_file(root, extension, project).with_extension("files")
}

/// The most an attached image may weigh.
pub const MAX_ATTACHMENT_BYTES: usize = 16 * 1024 * 1024;

/// The extension a stored image gets, from what its first bytes say it is; `None` for anything that is not a known image.
pub fn image_extension(bytes: &[u8]) -> Option<&'static str> {
  match bytes {
    [0x89, b'P', b'N', b'G', ..] => Some("png"),
    [0xff, 0xd8, 0xff, ..] => Some("jpg"),
    [b'G', b'I', b'F', b'8', ..] => Some("gif"),
    [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("webp"),
    _ => None,
  }
}

/// Stores `bytes` as an image in `dir` under a name made from its content, so that attaching the same picture twice keeps one file.
/// Returns the name.
pub fn write_attachment(dir: &Path, bytes: &[u8]) -> Result<String, String> {
  let extension = image_extension(bytes).ok_or("Only PNG, JPEG, GIF and WebP images can be attached.")?;
  if bytes.len() > MAX_ATTACHMENT_BYTES {
    return Err("This image is too large to attach.".into());
  }
  let digest = Sha256::digest(bytes);
  let key: String = digest.iter().take(12).map(|byte| format!("{byte:02x}")).collect();
  let name = format!("{key}.{extension}");
  fs::create_dir_all(dir).map_err(|error| format!("Could not save the image: {error}"))?;
  let file = dir.join(&name);
  if !file.exists() {
    fs::write(&file, bytes).map_err(|error| format!("Could not save the image: {error}"))?;
  }
  Ok(name)
}

/// Whether `name` is a plain file name such as [`write_attachment`] makes, so that no reference can leave the attachment folder.
pub fn is_attachment_name(name: &str) -> bool {
  !name.is_empty() && name.len() < 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '.') && !name.starts_with('.') && !name.contains("..")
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

/// Held while a document is read, changed and written again, so that two writers of the app never work from the same state.
static UPDATES: Mutex<()> = Mutex::new(());

/// Changes the document in `file` as one step: `change` is given what is saved now and returns what to save, or `None` to leave
/// it. No other update of the app runs in between.
pub fn update_data(file: &Path, change: &mut dyn FnMut(Option<Value>) -> Result<Option<Value>, String>) -> Result<(), String> {
  let _held = UPDATES.lock().unwrap_or_else(PoisonError::into_inner);
  match change(read_data(file)?)? {
    Some(value) => write_data(file, &value),
    None => Ok(()),
  }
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
