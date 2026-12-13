//! Secrets shared by every project and profile: named values (signing passwords, API keys) and whole files (keystores, service
//! account keys) that terminals and the command line tool hand to programs as environment variables. The contents live in the
//! macOS Keychain; only the names, categories and file names are written to `secrets.json`.

use crate::accounts::{KeychainStore, TokenStore};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use std::{
  fs, io,
  path::{Path, PathBuf},
  sync::Mutex,
};

/// The Keychain namespace of secrets, apart from every profile's account tokens.
pub(crate) const NAMESPACE: &str = "secret";

/// How many base64 characters one Keychain item holds. `security -i` reads one line of limited length, so a file goes in pieces.
const CHUNK: usize = 2000;

/// The most a stored file can weigh, so a wrong pick (a disk image) does not fill the Keychain.
pub const MAX_FILE_BYTES: usize = 256 * 1024;

/// The values of the last read, so starting a terminal does not ask the Keychain again.
static CACHE: Mutex<Option<Vec<Entry>>> = Mutex::new(None);

/// What a secret holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
  /// A single-line value; programs get the text itself.
  Text,
  /// A file; programs get the path of a private copy and `file_name` is that copy's name.
  File { file_name: String },
}

/// One stored secret as the list shows it, without its content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Secret {
  pub name: String,
  /// The group it is listed under; empty for none.
  pub category: String,
  pub kind: Kind,
  /// How many Keychain items hold a file's content (0 for text).
  chunks: usize,
}

/// A secret with its value, ready for an environment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
  pub name: String,
  pub category: String,
  /// The text, or for a file the path of its private copy.
  pub value: String,
}

/// Whether `name` can be an environment variable: letters, digits and underscores, not starting with a digit.
pub fn is_valid_name(name: &str) -> bool {
  !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The Keychain key of one piece of a file.
fn chunk_key(name: &str, index: usize) -> String {
  format!("{name}#{index}")
}

/// The list of stored secrets and where it is kept.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Secrets {
  path: PathBuf,
  /// In the order they were added.
  pub items: Vec<Secret>,
}

impl Secrets {
  /// Reads the list from `path`; a missing or damaged file gives an empty list. The first versions wrote a plain array of names.
  pub fn load(path: &Path) -> Self {
    let mut items = Vec::new();
    if let Some(Value::Array(values)) = ws_storage::read_json(path) {
      for value in values {
        let item = match &value {
          Value::String(name) => Some(Secret { name: name.clone(), category: String::new(), kind: Kind::Text, chunks: 0 }),
          Value::Object(object) => object.get("name").and_then(Value::as_str).map(|name| Secret {
            name: name.to_owned(),
            category: object.get("category").and_then(Value::as_str).unwrap_or_default().to_owned(),
            kind: match object.get("file").and_then(Value::as_str) {
              Some(file_name) => Kind::File { file_name: file_name.to_owned() },
              None => Kind::Text,
            },
            chunks: object.get("chunks").and_then(Value::as_u64).unwrap_or(0) as usize,
          }),
          _ => None,
        };
        if let Some(item) = item.filter(|item| is_valid_name(&item.name)) {
          items.push(item);
        }
      }
    }
    Self { path: path.to_owned(), items }
  }

  /// The categories in use, in the order they first appear.
  pub fn categories(&self) -> Vec<String> {
    let mut categories: Vec<String> = Vec::new();
    for item in &self.items {
      if !item.category.is_empty() && !categories.contains(&item.category) {
        categories.push(item.category.clone());
      }
    }
    categories
  }

  /// Stores a single-line `value` under `name` in the system Keychain.
  pub fn set(&mut self, name: &str, category: &str, value: &str) -> Result<(), String> {
    self.set_in(&KeychainStore::new(Some(NAMESPACE.into())), name, category, value)
  }

  /// Stores the file at `path` under `name` in the system Keychain.
  pub fn set_file(&mut self, name: &str, category: &str, path: &Path) -> Result<(), String> {
    self.set_file_in(&KeychainStore::new(Some(NAMESPACE.into())), name, category, path)
  }

  /// [`Secrets::set`] with the store chosen by the caller, for tests.
  pub fn set_in(&mut self, store: &dyn TokenStore, name: &str, category: &str, value: &str) -> Result<(), String> {
    check_name(name)?;
    if value.is_empty() {
      return Err("Enter a value.".into());
    }
    if value.chars().any(char::is_control) {
      return Err("A value with several lines is stored as a file.".into());
    }
    self.drop_pieces(store, name);
    store.set(name, value)?;
    self.record(Secret { name: name.to_owned(), category: category.trim().to_owned(), kind: Kind::Text, chunks: 0 })
  }

  /// [`Secrets::set_file`] with the store chosen by the caller, for tests.
  pub fn set_file_in(&mut self, store: &dyn TokenStore, name: &str, category: &str, path: &Path) -> Result<(), String> {
    check_name(name)?;
    let bytes = fs::read(path).map_err(|error| format!("Could not read the file: {error}"))?;
    let file_name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    self.set_bytes_in(store, name, category, file_name, &bytes)
  }

  /// Stores `bytes` as a file secret. `file_name` is reduced to a plain, visible file name, because the private copy is written
  /// under it; a bundle from another machine is not trusted to hold a safe one.
  pub(crate) fn set_bytes_in(&mut self, store: &dyn TokenStore, name: &str, category: &str, file_name: &str, bytes: &[u8]) -> Result<(), String> {
    check_name(name)?;
    if bytes.is_empty() {
      return Err("The file is empty.".into());
    }
    if bytes.len() > MAX_FILE_BYTES {
      return Err(format!("The file is larger than {} KB.", MAX_FILE_BYTES / 1024));
    }
    let file_name = Path::new(file_name)
      .file_name()
      .and_then(|name| name.to_str())
      .filter(|name| !name.is_empty() && !name.starts_with('.'))
      .unwrap_or("secret")
      .to_owned();
    let encoded = STANDARD.encode(bytes);
    let pieces: Vec<&str> = encoded.as_bytes().chunks(CHUNK).map(|piece| std::str::from_utf8(piece).unwrap_or_default()).collect();
    self.drop_pieces(store, name);
    store.delete(name);
    for (index, piece) in pieces.iter().enumerate() {
      store.set(&chunk_key(name, index), piece)?;
    }
    self.record(Secret { name: name.to_owned(), category: category.trim().to_owned(), kind: Kind::File { file_name }, chunks: pieces.len() })
  }

  /// Changes the category of a secret without touching its content.
  pub fn set_category(&mut self, name: &str, category: &str) -> Result<(), String> {
    if let Some(item) = self.items.iter_mut().find(|item| item.name == name) {
      item.category = category.trim().to_owned();
    }
    self.save().map_err(|error| format!("Could not save the list of secrets: {error}"))?;
    forget_cache();
    Ok(())
  }

  /// Gives a secret a new name and keeps its content, category and kind.
  pub fn rename(&mut self, old: &str, new: &str) -> Result<(), String> {
    self.rename_in(&KeychainStore::new(Some(NAMESPACE.into())), old, new)
  }

  /// [`Secrets::rename`] with the store chosen by the caller, for tests.
  pub fn rename_in(&mut self, store: &dyn TokenStore, old: &str, new: &str) -> Result<(), String> {
    check_name(new)?;
    let Some(item) = self.items.iter().find(|item| item.name == old).cloned() else {
      return Err(format!("There is no secret named {old}."));
    };
    if old == new {
      return Ok(());
    }
    if self.items.iter().any(|other| other.name == new) {
      return Err(format!("A secret named {new} already exists."));
    }
    // Every Keychain item is copied under the new name before the old ones go, so a failure loses nothing.
    let keys: Vec<(String, String)> = match item.kind {
      Kind::Text => vec![(old.to_owned(), new.to_owned())],
      Kind::File { .. } => (0..item.chunks).map(|index| (chunk_key(old, index), chunk_key(new, index))).collect(),
    };
    for (from, to) in &keys {
      let value = store.get(from).ok_or_else(|| format!("The content of {old} is missing from the Keychain."))?;
      store.set(to, &value)?;
    }
    for (from, _) in &keys {
      store.delete(from);
    }
    if let Some(entry) = self.items.iter_mut().find(|entry| entry.name == old) {
      entry.name = new.to_owned();
    }
    forget_cache();
    self.save().map_err(|error| format!("Could not save the list of secrets: {error}"))
  }

  /// Puts `secret` in the list (replacing one with the same name) and saves it.
  fn record(&mut self, secret: Secret) -> Result<(), String> {
    match self.items.iter_mut().find(|item| item.name == secret.name) {
      Some(existing) => *existing = secret,
      None => self.items.push(secret),
    }
    forget_cache();
    self.save().map_err(|error| format!("Could not save the list of secrets: {error}"))
  }

  /// Deletes the Keychain items of an earlier file under `name`, which a new value replaces.
  fn drop_pieces(&self, store: &dyn TokenStore, name: &str) {
    if let Some(item) = self.items.iter().find(|item| item.name == name) {
      for index in 0..item.chunks {
        store.delete(&chunk_key(name, index));
      }
    }
  }

  /// Deletes a secret and its content.
  pub fn remove(&mut self, name: &str) {
    self.remove_in(&KeychainStore::new(Some(NAMESPACE.into())), name);
  }

  /// [`Secrets::remove`] with the store chosen by the caller, for tests.
  pub fn remove_in(&mut self, store: &dyn TokenStore, name: &str) {
    self.drop_pieces(store, name);
    store.delete(name);
    self.items.retain(|item| item.name != name);
    let _ = self.save();
    forget_cache();
  }

  /// Writes the list to the file.
  fn save(&self) -> io::Result<()> {
    let values = self.items.iter().map(|item| {
      let mut object = json!({ "name": item.name, "category": item.category });
      if let Kind::File { file_name } = &item.kind {
        object["file"] = json!(file_name);
        object["chunks"] = json!(item.chunks);
      }
      object
    });
    ws_storage::write_json(&self.path, &Value::Array(values.collect()))
  }

  /// The bytes of a stored file, put together from its Keychain items.
  pub fn file_bytes_in(&self, store: &dyn TokenStore, name: &str) -> Option<Vec<u8>> {
    let item = self.items.iter().find(|item| item.name == name)?;
    let mut encoded = String::new();
    for index in 0..item.chunks {
      encoded.push_str(&store.get(&chunk_key(name, index))?);
    }
    STANDARD.decode(encoded).ok()
  }

  /// Every secret with its value, read from the Keychain; a file is written to `files` (a private folder) and its value is the
  /// path. Slow: call it off the interface thread, or use [`environment`].
  pub fn values_in(&self, store: &dyn TokenStore, files: &Path) -> Vec<Entry> {
    self
      .items
      .iter()
      .filter_map(|item| {
        let value = match &item.kind {
          Kind::Text => store.get(&item.name)?,
          Kind::File { file_name } => write_private(&files.join(&item.name), file_name, &self.file_bytes_in(store, &item.name)?).ok()?,
        };
        Some(Entry { name: item.name.clone(), category: item.category.clone(), value })
      })
      .collect()
  }
}

/// Refuses a name that cannot be an environment variable.
fn check_name(name: &str) -> Result<(), String> {
  if is_valid_name(name) {
    Ok(())
  } else {
    Err("A name has letters, digits and underscores, and does not start with a digit.".into())
  }
}

/// Writes `bytes` as `directory/file_name`, readable by the user only, and returns the path. A copy that already has these
/// bytes is left alone.
fn write_private(directory: &Path, file_name: &str, bytes: &[u8]) -> io::Result<String> {
  let path = directory.join(file_name);
  if fs::read(&path).is_ok_and(|current| current == bytes) {
    return Ok(path.to_string_lossy().into_owned());
  }
  let mut builder = fs::DirBuilder::new();
  builder.recursive(true);
  // Unix restricts the directory to the user; other platforms keep the user profile's own access rules.
  #[cfg(unix)]
  std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
  builder.create(directory)?;
  // The copy is replaced through a temporary file so a program reading it never sees half of it.
  let temporary = directory.join(format!(".{file_name}.tmp"));
  let mut options = fs::OpenOptions::new();
  options.write(true).create(true).truncate(true);
  // Unix makes the copy readable by the user only; other platforms rely on the profile's access rules.
  #[cfg(unix)]
  std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
  let mut file = options.open(&temporary)?;
  io::Write::write_all(&mut file, bytes)?;
  fs::rename(&temporary, &path)?;
  Ok(path.to_string_lossy().into_owned())
}

/// Where the private copies of stored files are made, next to the list.
pub fn files_directory(list: &Path) -> PathBuf {
  list.with_file_name("secret-files")
}

/// Drops the remembered values, so the next [`environment`] reads the Keychain again.
fn forget_cache() {
  if let Ok(mut cache) = CACHE.lock() {
    *cache = None;
  }
}

/// The secrets a new terminal gets. The first call reads the Keychain; later calls reuse the result until a secret changes.
/// [`warm`] does the first read in the background.
pub fn environment(list: &Path) -> Vec<Entry> {
  if let Some(values) = CACHE.lock().ok().and_then(|cache| cache.clone()) {
    return values;
  }
  let values = Secrets::load(list).values_in(&KeychainStore::new(Some(NAMESPACE.into())), &files_directory(list));
  if let Ok(mut cache) = CACHE.lock() {
    *cache = Some(values.clone());
  }
  values
}

/// Keeps the entries that `trust` lets a process of `kind` started in the project at `root` receive. Nothing is kept for a project
/// that is not trusted, and a secret without a covering grant never is.
pub fn filter_granted(entries: Vec<Entry>, trust: &ws_storage::Trust, root: &Path, kind: ws_storage::ProcessKind) -> Vec<Entry> {
  entries.into_iter().filter(|entry| trust.allows(&entry.name, root, kind)).collect()
}

/// The secrets a process of `kind` started in the project at `root` may receive: [`environment`] limited by [`filter_granted`].
/// When nothing can be granted (no trust, no grant) the Keychain is not read at all.
pub fn granted_environment(list: &Path, trust: &ws_storage::Trust, root: &Path, kind: ws_storage::ProcessKind) -> Vec<Entry> {
  if !trust.is_trusted(root) || trust.grants.is_empty() {
    return Vec::new();
  }
  filter_granted(environment(list), trust, root, kind)
}

/// Reads the Keychain on a background thread so that the first terminal does not wait for it.
pub fn warm(list: PathBuf) {
  std::thread::spawn(move || {
    environment(&list);
  });
}
