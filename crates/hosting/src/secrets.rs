//! Secrets shared by every project and profile: named values (signing passwords, API keys) and whole files (keystores, service
//! account keys) that terminals and the command line tool hand to programs as environment variables. The contents live in the
//! macOS Keychain; only the names, categories, descriptions and file names are written to `secrets.json`.

use crate::accounts::{KeychainStore, TokenStore};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use std::{
  fs, io,
  path::{Path, PathBuf},
  sync::Mutex,
  time::{Duration, Instant, SystemTime},
};

/// The Keychain namespace of secrets, apart from every profile's account tokens.
pub(crate) const NAMESPACE: &str = "secret";

/// How many base64 characters one Keychain item holds. `security -i` reads one line of limited length, so a file goes in pieces.
const CHUNK: usize = 2000;

/// The longest text value kept in one Keychain item, with room for the escaping of quotes. A longer one (a certificate in base64)
/// goes in pieces like a file.
const TEXT_LIMIT: usize = 1500;

/// The most a stored file can weigh, so a wrong pick (a disk image) does not fill the Keychain.
pub const MAX_FILE_BYTES: usize = 256 * 1024;

/// How long values read from the Keychain stay in memory.
const CACHE_LIFETIME: Duration = Duration::from_secs(15 * 60);

/// The values of the last read, so starting a terminal does not ask the Keychain again.
static CACHE: Mutex<ValueCache> = Mutex::new(ValueCache::new(CACHE_LIFETIME));

/// Secret values held in memory for a limited time. They are read again when they are older than the lifetime, and when the list
/// file they were read from changes (another window or the command line tool saved it).
pub struct ValueCache {
  lifetime: Duration,
  held: Option<Held>,
}

/// One read of the values and what it was made from.
struct Held {
  list: PathBuf,
  stamp: Option<(SystemTime, u64)>,
  at: Instant,
  values: Vec<Entry>,
}

/// The modification time and size of the list file, which change whenever it is saved.
fn stamp(list: &Path) -> Option<(SystemTime, u64)> {
  let metadata = fs::metadata(list).ok()?;
  Some((metadata.modified().ok()?, metadata.len()))
}

impl ValueCache {
  /// An empty cache whose values live for `lifetime`.
  pub const fn new(lifetime: Duration) -> Self {
    Self { lifetime, held: None }
  }

  /// The held values of the list at `list`; `read` is called when there are none that are still good.
  pub fn get_or_read(&mut self, list: &Path, read: impl FnOnce() -> Vec<Entry>) -> Vec<Entry> {
    self.forget_expired();
    let current = stamp(list);
    if let Some(held) = self.held.as_ref().filter(|held| held.list == list && held.stamp == current) {
      return held.values.clone();
    }
    let values = read();
    self.held = Some(Held { list: list.to_path_buf(), stamp: current, at: Instant::now(), values: values.clone() });
    values
  }

  /// Drops values that are older than the lifetime.
  pub fn forget_expired(&mut self) {
    if self.held.as_ref().is_some_and(|held| held.at.elapsed() >= self.lifetime) {
      self.held = None;
    }
  }

  /// Drops the values, so the next read asks the store again.
  pub fn forget(&mut self) {
    self.held = None;
  }

  /// Whether any value is in memory.
  pub fn is_empty(&self) -> bool {
    self.held.is_none()
  }
}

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
  /// What the secret is for, in the user's words; empty for none. It is not secret and lives in the list file.
  pub description: String,
  pub kind: Kind,
  /// How many Keychain items hold the content of a file or of a long text; 0 for a text kept in one item under its name.
  chunks: usize,
  /// Which version of the content the items belong to. A replacement writes the next version beside the current one and switches
  /// to it only when every item is stored and read back, so a failed replacement leaves the current content untouched.
  generation: u32,
}

/// Keychain items that are being written for a version that is not in the list yet. Recorded before the first item is stored, so
/// items left behind by a crash or a failed cleanup can be found and deleted later.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Staged {
  name: String,
  generation: u32,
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

/// The Keychain key of one piece of a file. Version 0 is the layout that existed before versions, so older files stay readable.
fn chunk_key(name: &str, generation: u32, index: usize) -> String {
  if generation == 0 {
    format!("{name}#{index}")
  } else {
    format!("{name}#g{generation}#{index}")
  }
}

/// The list of stored secrets and where it is kept.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Secrets {
  path: PathBuf,
  /// In the order they were added.
  pub items: Vec<Secret>,
  /// Versions being written or abandoned; see [`Staged`].
  staged: Vec<Staged>,
}

impl Secrets {
  /// Reads the list from `path`; a missing or damaged file gives an empty list. The first versions wrote a plain array of names.
  pub fn load(path: &Path) -> Self {
    let mut items = Vec::new();
    let mut staged = Vec::new();
    if let Some(Value::Array(values)) = ws_storage::read_json(path) {
      for value in values {
        let item = match &value {
          Value::String(name) => {
            Some(Secret { name: name.clone(), category: String::new(), description: String::new(), kind: Kind::Text, chunks: 0, generation: 0 })
          }
          Value::Object(object) if object.get("staged").and_then(Value::as_bool) == Some(true) => {
            if let Some(name) = object.get("name").and_then(Value::as_str) {
              staged.push(Staged {
                name: name.to_owned(),
                generation: object.get("generation").and_then(Value::as_u64).unwrap_or(0) as u32,
                chunks: object.get("chunks").and_then(Value::as_u64).unwrap_or(0) as usize,
              });
            }
            None
          }
          Value::Object(object) => object.get("name").and_then(Value::as_str).map(|name| Secret {
            name: name.to_owned(),
            category: object.get("category").and_then(Value::as_str).unwrap_or_default().to_owned(),
            description: object.get("description").and_then(Value::as_str).unwrap_or_default().to_owned(),
            kind: match object.get("file").and_then(Value::as_str) {
              Some(file_name) => Kind::File { file_name: file_name.to_owned() },
              None => Kind::Text,
            },
            chunks: object.get("chunks").and_then(Value::as_u64).unwrap_or(0) as usize,
            generation: object.get("generation").and_then(Value::as_u64).unwrap_or(0) as u32,
          }),
          _ => None,
        };
        if let Some(item) = item.filter(|item| is_valid_name(&item.name)) {
          items.push(item);
        }
      }
    }
    Self { path: path.to_owned(), items, staged }
  }

  /// Reads the list again before a change. Another window or the command line tool may have saved it since it was loaded, and
  /// writing the old copy back would undo that. A file that cannot be read leaves the list in memory as it is.
  fn refresh(&mut self) {
    if matches!(ws_storage::read_json(&self.path), Some(Value::Array(_))) {
      *self = Self::load(&self.path);
    }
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
  ///
  /// The old value is replaced only after the new one is stored and read back; any failure puts the old value back.
  pub fn set_in(&mut self, store: &dyn TokenStore, name: &str, category: &str, value: &str) -> Result<(), String> {
    self.refresh();
    check_name(name)?;
    if value.is_empty() {
      return Err("Enter a value.".into());
    }
    if value.chars().any(char::is_control) {
      return Err("A value with several lines is stored as a file.".into());
    }
    if value.len() > TEXT_LIMIT {
      if value.len() > MAX_FILE_BYTES {
        return Err(format!("The value is larger than {} KB.", MAX_FILE_BYTES / 1024));
      }
      return self.store_pieces(store, name, category, Kind::Text, value.as_bytes());
    }
    self.clean_abandoned_in(store);
    let old = self.items.iter().find(|item| item.name == name).cloned();
    // What the single Keychain item holds now, to put it back if the replacement fails at any stage.
    let previous = old.as_ref().filter(|old| old.chunks == 0).and_then(|_| store.get(name));
    let restore = |store: &dyn TokenStore| match &previous {
      Some(previous) => {
        let _ = store.set(name, previous);
      }
      None => store.delete(name),
    };
    if let Err(error) = store.set(name, value) {
      restore(store);
      return Err(error);
    }
    if store.get(name).as_deref() != Some(value) {
      restore(store);
      return Err("The Keychain did not keep the new value. The previous value is unchanged.".into());
    }
    let secret =
      Secret { name: name.to_owned(), category: category.trim().to_owned(), description: String::new(), kind: Kind::Text, chunks: 0, generation: 0 };
    if let Err(error) = self.commit(secret) {
      restore(store);
      return Err(error);
    }
    // Only now are the pieces of the content this value replaces no longer needed.
    if let Some(old) = old.filter(|old| old.chunks > 0) {
      delete_pieces(store, &old);
    }
    Ok(())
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
  ///
  /// The new content is stored as a new version beside the current one, read back, and only then does the list switch to it and
  /// the old items go. A failure at any stage deletes what was staged and leaves the current content readable.
  pub fn set_bytes_in(&mut self, store: &dyn TokenStore, name: &str, category: &str, file_name: &str, bytes: &[u8]) -> Result<(), String> {
    self.refresh();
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
    self.store_pieces(store, name, category, Kind::File { file_name }, bytes)
  }

  /// Stores content that does not fit one Keychain item, for a file or a long text, as described at [`Secrets::set_bytes_in`].
  fn store_pieces(&mut self, store: &dyn TokenStore, name: &str, category: &str, kind: Kind, bytes: &[u8]) -> Result<(), String> {
    let encoded = STANDARD.encode(bytes);
    let pieces: Vec<&str> = encoded.as_bytes().chunks(CHUNK).map(|piece| std::str::from_utf8(piece).unwrap_or_default()).collect();
    self.clean_abandoned_in(store);
    let old = self.items.iter().find(|item| item.name == name).cloned();
    let generation = old.as_ref().map_or(1, |old| old.generation + 1);
    // 1. Record the intent, so items left behind by a crash can be found.
    let staged = Staged { name: name.to_owned(), generation, chunks: pieces.len() };
    self.staged.push(staged.clone());
    if let Err(error) = self.save() {
      self.staged.retain(|other| *other != staged);
      return Err(format!("Could not save the list of secrets: {error}"));
    }
    // 2. Store every piece under the new version and read it back.
    let stored = pieces.iter().enumerate().try_for_each(|(index, piece)| {
      let key = chunk_key(name, generation, index);
      store.set(&key, piece)?;
      if store.get(&key).as_deref() == Some(*piece) {
        Ok(())
      } else {
        Err("The Keychain did not keep every part of the content. The previous content is unchanged.".to_owned())
      }
    });
    if let Err(error) = stored {
      self.abandon(store, &staged);
      return Err(error);
    }
    // 3. Switch the list to the new version; the marker goes in the same write.
    self.staged.retain(|other| *other != staged);
    let secret =
      Secret { name: name.to_owned(), category: category.trim().to_owned(), description: String::new(), kind, chunks: pieces.len(), generation };
    if let Err(error) = self.commit(secret) {
      self.staged.push(staged.clone());
      self.abandon(store, &staged);
      return Err(error);
    }
    // 4. The old content is not needed any more.
    if let Some(old) = old {
      if old.chunks > 0 {
        delete_pieces(store, &old);
      } else {
        store.delete(name);
      }
    }
    Ok(())
  }

  /// Deletes the items of a version that was not committed. The marker is forgotten only once every item is verified gone, so a
  /// store that cannot delete does not lose track of what it still holds.
  fn abandon(&mut self, store: &dyn TokenStore, staged: &Staged) {
    if discard(store, staged) {
      self.staged.retain(|other| other != staged);
    }
    // A failure to write the list is harmless: the marker stays and the next change deletes the same items again.
    let _ = self.save();
  }

  /// Deletes the items of versions that a crash or a failed cleanup left behind. A version that the list already uses is never
  /// touched; only its stale marker goes. A marker whose items could not be deleted stays for the next attempt.
  pub fn clean_abandoned_in(&mut self, store: &dyn TokenStore) {
    if self.staged.is_empty() {
      return;
    }
    let pending = std::mem::take(&mut self.staged);
    self.staged = pending
      .into_iter()
      .filter(|staged| {
        let in_use = self.items.iter().any(|item| item.name == staged.name && item.generation == staged.generation);
        !in_use && !discard(store, staged)
      })
      .collect();
    let _ = self.save();
  }

  /// Changes the category of a secret without touching its content.
  pub fn set_category(&mut self, name: &str, category: &str) -> Result<(), String> {
    self.refresh();
    if let Some(item) = self.items.iter_mut().find(|item| item.name == name) {
      item.category = category.trim().to_owned();
    }
    self.save().map_err(|error| format!("Could not save the list of secrets: {error}"))?;
    forget_cache();
    Ok(())
  }

  /// Says what a secret is for, without touching its content; empty text removes the description.
  pub fn set_description(&mut self, name: &str, description: &str) -> Result<(), String> {
    self.refresh();
    let Some(index) = self.items.iter().position(|item| item.name == name) else {
      return Err(format!("There is no secret named {name}."));
    };
    // One line: the list and the command line tool print it beside the name.
    let description = description.split_whitespace().collect::<Vec<_>>().join(" ");
    let previous = std::mem::replace(&mut self.items[index].description, description);
    if let Err(error) = self.save() {
      self.items[index].description = previous;
      return Err(format!("Could not save the list of secrets: {error}"));
    }
    Ok(())
  }

  /// Gives a secret a new name and keeps its content, category, description and kind.
  pub fn rename(&mut self, old: &str, new: &str) -> Result<(), String> {
    self.rename_in(&KeychainStore::new(Some(NAMESPACE.into())), old, new)
  }

  /// [`Secrets::rename`] with the store chosen by the caller, for tests.
  pub fn rename_in(&mut self, store: &dyn TokenStore, old: &str, new: &str) -> Result<(), String> {
    self.refresh();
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
    self.clean_abandoned_in(store);
    // Every Keychain item is copied under the new name and read back before the list changes, and the old ones go only after
    // the list is saved, so a failure at any stage loses nothing.
    let keys: Vec<(String, String)> = match item.chunks {
      0 => vec![(old.to_owned(), new.to_owned())],
      chunks => (0..chunks).map(|index| (chunk_key(old, item.generation, index), chunk_key(new, item.generation, index))).collect(),
    };
    let discard_copies = |store: &dyn TokenStore| keys.iter().for_each(|(_, to)| store.delete(to));
    for (from, to) in &keys {
      let copied = store
        .get(from)
        .ok_or_else(|| format!("The content of {old} is missing from the Keychain."))
        .and_then(|value| store.set(to, &value).map(|()| value))
        .and_then(
          |value| if store.get(to).as_deref() == Some(value.as_str()) { Ok(()) } else { Err("The Keychain did not keep the copy.".to_owned()) },
        );
      if let Err(error) = copied {
        discard_copies(store);
        return Err(error);
      }
    }
    let previous = self.items.clone();
    if let Some(entry) = self.items.iter_mut().find(|entry| entry.name == old) {
      entry.name = new.to_owned();
    }
    if let Err(error) = self.save() {
      self.items = previous;
      discard_copies(store);
      return Err(format!("Could not save the list of secrets: {error}"));
    }
    keys.iter().for_each(|(from, _)| store.delete(from));
    self.delete_copy(old);
    forget_cache();
    Ok(())
  }

  /// Deletes the plain copy of a file secret. The name is checked because it becomes a path and comes from a file.
  fn delete_copy(&self, name: &str) {
    if is_valid_name(name) {
      let _ = fs::remove_dir_all(files_directory(&self.path).join(name));
    }
  }

  /// Puts `secret` in the list (replacing one with the same name) and saves it. If the list cannot be saved it is left as it was.
  fn commit(&mut self, secret: Secret) -> Result<(), String> {
    let previous = self.items.clone();
    match self.items.iter_mut().find(|item| item.name == secret.name) {
      // A new value keeps what was written about the secret.
      Some(existing) => *existing = Secret { description: std::mem::take(&mut existing.description), ..secret },
      None => self.items.push(secret),
    }
    if let Err(error) = self.save() {
      self.items = previous;
      return Err(format!("Could not save the list of secrets: {error}"));
    }
    // A secret that stopped being a file keeps no copy of it.
    if let Some(item) =
      self.items.iter().find(|item| item.kind == Kind::Text && previous.iter().any(|old| old.name == item.name && old.kind != Kind::Text))
    {
      self.delete_copy(&item.name);
    }
    forget_cache();
    Ok(())
  }

  /// Deletes a secret and its content.
  pub fn remove(&mut self, name: &str) -> Result<(), String> {
    self.remove_in(&KeychainStore::new(Some(NAMESPACE.into())), name)
  }

  /// [`Secrets::remove`] with the store chosen by the caller, for tests. The list changes first: if it cannot be saved the secret
  /// stays listed with its content, and a failed deletion of the content only leaves unreachable items that cleanup finds.
  pub fn remove_in(&mut self, store: &dyn TokenStore, name: &str) -> Result<(), String> {
    self.refresh();
    let Some(item) = self.items.iter().find(|item| item.name == name).cloned() else { return Ok(()) };
    let previous = self.items.clone();
    self.items.retain(|other| other.name != name);
    if let Err(error) = self.save() {
      self.items = previous;
      return Err(format!("Could not save the list of secrets: {error}"));
    }
    delete_pieces(store, &item);
    store.delete(name);
    self.delete_copy(name);
    forget_cache();
    Ok(())
  }

  /// Writes the list to the file, followed by the markers of versions that are being written.
  fn save(&self) -> io::Result<()> {
    let values = self.items.iter().map(|item| {
      let mut object = json!({ "name": item.name, "category": item.category });
      if !item.description.is_empty() {
        object["description"] = json!(item.description);
      }
      if let Kind::File { file_name } = &item.kind {
        object["file"] = json!(file_name);
      }
      if item.chunks > 0 {
        object["chunks"] = json!(item.chunks);
        if item.generation > 0 {
          object["generation"] = json!(item.generation);
        }
      }
      object
    });
    let markers =
      self.staged.iter().map(|staged| json!({ "staged": true, "name": staged.name, "generation": staged.generation, "chunks": staged.chunks }));
    ws_storage::write_json(&self.path, &Value::Array(values.chain(markers).collect()))
  }

  /// The value of a text secret, from its one item or put together from its pieces.
  pub(crate) fn text_in(&self, store: &dyn TokenStore, item: &Secret) -> Option<String> {
    match item.chunks {
      0 => store.get(&item.name),
      _ => String::from_utf8(self.file_bytes_in(store, &item.name)?).ok(),
    }
  }

  /// The bytes of content stored in pieces, put together from its Keychain items.
  pub fn file_bytes_in(&self, store: &dyn TokenStore, name: &str) -> Option<Vec<u8>> {
    let item = self.items.iter().find(|item| item.name == name)?;
    let mut encoded = String::new();
    for index in 0..item.chunks {
      encoded.push_str(&store.get(&chunk_key(name, item.generation, index))?);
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
          Kind::Text => self.text_in(store, item)?,
          Kind::File { file_name } => write_copy(&files.join(&item.name), file_name, &self.file_bytes_in(store, &item.name)?).ok()?,
        };
        Some(Entry { name: item.name.clone(), category: item.category.clone(), value })
      })
      .collect()
  }
}

/// Deletes the items of a staged version and reports whether every one of them is gone.
fn discard(store: &dyn TokenStore, staged: &Staged) -> bool {
  (0..staged.chunks).fold(true, |gone, index| {
    let key = chunk_key(&staged.name, staged.generation, index);
    store.delete(&key);
    gone && store.get(&key).is_none()
  })
}

/// Deletes the Keychain items that hold a file's content.
fn delete_pieces(store: &dyn TokenStore, item: &Secret) {
  for index in 0..item.chunks {
    store.delete(&chunk_key(&item.name, item.generation, index));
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

/// Writes `bytes` as `directory/file_name`, readable by the user only, and returns the path. The write is atomic through a new
/// temporary file, a link planted at the destination is removed instead of followed, and copies under an earlier name go.
fn write_copy(directory: &Path, file_name: &str, bytes: &[u8]) -> io::Result<String> {
  let path = directory.join(file_name);
  // A link planted where the folder of the copy belongs is removed: following it would write, and delete other files, elsewhere.
  if fs::symlink_metadata(directory).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
    fs::remove_file(directory)?;
  }
  let mut builder = fs::DirBuilder::new();
  builder.recursive(true);
  // Unix restricts the directory to the user; other platforms keep the user profile's own access rules.
  #[cfg(unix)]
  std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
  builder.create(directory)?;
  // A directory that already existed may have been widened since it was made.
  #[cfg(unix)]
  fs::set_permissions(directory, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
  for other in fs::read_dir(directory)?.flatten() {
    if other.file_name() != file_name {
      let _ = fs::remove_file(other.path());
    }
  }
  if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
    fs::remove_file(&path)?;
  }
  ws_storage::write_private(&path, bytes)?;
  Ok(path.to_string_lossy().into_owned())
}

/// Where private copies of stored files are made; keep the materialized paths stable during a layout upgrade.
pub fn files_directory(list: &Path) -> PathBuf {
  let data = ws_storage::data_dir();
  if list == ws_storage::data_file(&data, "secrets.json") {
    return data.join("secret-files");
  }
  // Backup commands can target another organized data directory.
  if let Some(root) = list.parent().and_then(Path::parent) {
    if list == ws_storage::data_file(root, "secrets.json") && list.parent() == Some(root.join("config").as_path()) {
      return root.join("secret-files");
    }
  }
  list.with_file_name("secret-files")
}

/// Drops the remembered values, so the next [`environment`] reads the Keychain again.
fn forget_cache() {
  if let Ok(mut cache) = CACHE.lock() {
    cache.forget();
  }
}

/// The secrets a new terminal gets. The first call reads the Keychain; later calls reuse the result until a secret changes or the
/// values are [`CACHE_LIFETIME`] old. [`warm`] does the first read in the background.
pub fn environment(list: &Path) -> Vec<Entry> {
  let mut read = false;
  let values = match CACHE.lock() {
    Ok(mut cache) => cache.get_or_read(list, || {
      read = true;
      Secrets::load(list).values_in(&KeychainStore::new(Some(NAMESPACE.into())), &files_directory(list))
    }),
    Err(_) => Vec::new(),
  };
  // The values leave memory when their time is up, also when no terminal is started again.
  if read {
    std::thread::spawn(|| {
      std::thread::sleep(CACHE_LIFETIME);
      if let Ok(mut cache) = CACHE.lock() {
        cache.forget_expired();
      }
    });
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
