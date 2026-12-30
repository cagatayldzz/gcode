//! Project templates: folders the user marked, copied into a new folder to start a project. A copy leaves out what belongs to
//! one checkout or one machine: the Git history, build output, installed dependencies and environment files with secrets.

use serde_json::{json, Value};
use std::{
  fs, io,
  path::{Path, PathBuf},
};

/// The most files a template may hold.
pub const MAX_TEMPLATE_FILES: usize = 5_000;

/// The most bytes a template may hold.
pub const MAX_TEMPLATE_BYTES: u64 = 200 * 1024 * 1024;

/// Folders that are never copied.
const SKIPPED_FOLDERS: [&str; 9] = [".git", "node_modules", "target", "build", "dist", ".venv", "venv", "DerivedData", "__pycache__"];

/// One template.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template {
  pub name: String,
  pub folder: PathBuf,
}

/// The templates the user saved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Templates {
  pub items: Vec<Template>,
}

impl Templates {
  /// The file in the data directory.
  pub fn default_path() -> PathBuf {
    crate::data_file(&crate::data_dir(), "templates.json")
  }

  /// Reads the templates; a missing or damaged file gives none.
  pub fn load(path: &Path) -> Self {
    let root = crate::read_json(path).unwrap_or_default();
    let items = root
      .get("templates")
      .and_then(Value::as_array)
      .into_iter()
      .flatten()
      .filter_map(|item| Some(Template { name: item.get("name")?.as_str()?.to_owned(), folder: item.get("folder")?.as_str()?.into() }))
      .collect();
    Self { items }
  }

  /// Persist the templates.
  pub fn save(&self, path: &Path) -> io::Result<()> {
    let items: Vec<Value> = self.items.iter().map(|item| json!({ "name": item.name, "folder": item.folder.to_string_lossy() })).collect();
    crate::write_json(path, &json!({ "templates": items }))
  }

  /// Saves a folder as a template; one of the same name is replaced.
  pub fn add(&mut self, name: &str, folder: &Path) {
    self.items.retain(|item| item.name != name);
    self.items.push(Template { name: name.to_owned(), folder: folder.to_path_buf() });
  }

  /// Forgets a template; its folder stays.
  pub fn remove(&mut self, name: &str) {
    self.items.retain(|item| item.name != name);
  }
}

/// Whether a file holds settings or secrets of one machine. Example files (`.env.example`) are kept.
fn is_private(name: &str) -> bool {
  let example = name.ends_with(".example") || name.ends_with(".sample") || name.ends_with(".template");
  name == ".DS_Store" || ((name == ".env" || name.starts_with(".env.")) && !example) || name.ends_with(".pem") || name.ends_with(".key")
}

/// The files to copy, relative to the template, or why the template cannot be used. Links are not followed or copied.
fn files_of(template: &Path) -> Result<Vec<PathBuf>, String> {
  let mut folders = vec![PathBuf::new()];
  let mut files = Vec::new();
  let mut bytes = 0;
  while let Some(folder) = folders.pop() {
    let entries = fs::read_dir(template.join(&folder)).map_err(|error| format!("Could not read the template: {error}"))?;
    for entry in entries {
      let entry = entry.map_err(|error| format!("Could not read the template: {error}"))?;
      let kind = entry.file_type().map_err(|error| error.to_string())?;
      let name = entry.file_name();
      let text = name.to_string_lossy();
      if kind.is_dir() {
        if !SKIPPED_FOLDERS.contains(&text.as_ref()) {
          folders.push(folder.join(&name));
        }
      } else if kind.is_file() && !is_private(&text) {
        bytes += entry.metadata().map_err(|error| error.to_string())?.len();
        files.push(folder.join(&name));
        if files.len() > MAX_TEMPLATE_FILES || bytes > MAX_TEMPLATE_BYTES {
          return Err("This folder is too large to be a template (at most 5,000 files and 200 MB).".into());
        }
      }
    }
  }
  files.sort();
  Ok(files)
}

/// Copies a template into `destination`, which must not exist or be empty, and returns how many files were written. Nothing is
/// run and no file that exists is overwritten.
pub fn create_from_template(template: &Path, destination: &Path) -> Result<usize, String> {
  if !template.is_dir() {
    return Err("The template's folder is gone.".into());
  }
  if destination.starts_with(template) {
    return Err("Choose a folder outside the template.".into());
  }
  if fs::read_dir(destination).is_ok_and(|mut entries| entries.next().is_some()) {
    return Err("Choose a new or empty folder.".into());
  }
  let files = files_of(template)?;
  let failed = |error: io::Error| format!("Could not create the project: {error}");
  fs::create_dir_all(destination).map_err(failed)?;
  for file in &files {
    let target = destination.join(file);
    if let Some(parent) = target.parent() {
      fs::create_dir_all(parent).map_err(failed)?;
    }
    fs::copy(template.join(file), target).map_err(failed)?;
  }
  Ok(files.len())
}
