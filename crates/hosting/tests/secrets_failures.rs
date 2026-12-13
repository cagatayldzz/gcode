//! Injects storage failures at every stage of replacing, renaming and removing a secret and checks that the old content stays
//! readable and that nothing is left behind in the credential store.

use std::{
  collections::HashMap,
  fs,
  path::Path,
  sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Mutex,
  },
};
use ws_hosting::{Secrets, TokenStore};

/// An in-memory credential store whose writes and deletes can be made to fail, or to be silently dropped.
#[derive(Default)]
struct FaultyStore {
  items: Mutex<HashMap<String, String>>,
  /// Number of writes that still succeed; later writes fail. `usize::MAX` for no limit.
  writes_left: AtomicUsize,
  /// Whether every delete is ignored, like a store that cannot remove items.
  ignore_deletes: AtomicBool,
  /// Whether a write reports success but keeps nothing.
  drop_writes: AtomicBool,
}

impl FaultyStore {
  /// A store that behaves until a fault is injected.
  fn new() -> Self {
    let store = Self::default();
    store.writes_left.store(usize::MAX, Ordering::SeqCst);
    store
  }

  /// Allow `count` more writes, then fail every one.
  fn fail_after(&self, count: usize) {
    self.writes_left.store(count, Ordering::SeqCst);
  }

  /// Make writes work again.
  fn heal(&self) {
    self.writes_left.store(usize::MAX, Ordering::SeqCst);
    self.ignore_deletes.store(false, Ordering::SeqCst);
    self.drop_writes.store(false, Ordering::SeqCst);
  }

  /// The names of every stored item, sorted, to compare what a failed operation left behind.
  fn keys(&self) -> Vec<String> {
    let mut keys: Vec<String> = self.items.lock().unwrap().keys().cloned().collect();
    keys.sort();
    keys
  }
}

impl TokenStore for FaultyStore {
  /// Read an item.
  fn get(&self, key: &str) -> Option<String> {
    self.items.lock().unwrap().get(key).cloned()
  }

  /// Store an item unless a fault was injected.
  fn set(&self, key: &str, token: &str) -> Result<(), String> {
    let left = self.writes_left.load(Ordering::SeqCst);
    if left == 0 {
      return Err("The Keychain refused the write.".into());
    }
    if left != usize::MAX {
      self.writes_left.store(left - 1, Ordering::SeqCst);
    }
    if !self.drop_writes.load(Ordering::SeqCst) {
      self.items.lock().unwrap().insert(key.to_owned(), token.to_owned());
    }
    Ok(())
  }

  /// Remove an item unless deletes are being ignored.
  fn delete(&self, key: &str) {
    if !self.ignore_deletes.load(Ordering::SeqCst) {
      self.items.lock().unwrap().remove(key);
    }
  }
}

/// A file large enough for several Keychain items.
fn big(seed: u8) -> Vec<u8> {
  (0..9000u32).map(|n| (n as u8).wrapping_mul(7).wrapping_add(seed)).collect()
}

/// A list file in a fresh folder, with the files folder beside it.
fn setup() -> (tempfile::TempDir, std::path::PathBuf) {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("secrets.json");
  (directory, path)
}

/// The content of a stored file as a program would read it.
fn read_file(secrets: &Secrets, store: &dyn TokenStore, name: &str) -> Option<Vec<u8>> {
  secrets.file_bytes_in(store, name)
}

/// Replacing a file never destroys the old one: a write failing at any piece leaves it readable and leaves no staged items.
#[test]
fn a_failed_file_replacement_keeps_the_old_file_at_every_stage() {
  let (_directory, path) = setup();
  let store = FaultyStore::new();
  let mut secrets = Secrets::load(&path);
  secrets.set_bytes_in(&store, "KEYSTORE", "", "old.p12", &big(1)).unwrap();
  let keys_before = store.keys();
  assert!(keys_before.len() > 2, "the file must span several items");

  // Fail at the first write, in the middle, and at the last piece.
  for allowed in [0, 1, keys_before.len() - 1] {
    store.fail_after(allowed);
    let error = secrets.set_bytes_in(&store, "KEYSTORE", "", "new.p12", &big(2)).unwrap_err();
    assert!(error.contains("refused"), "{error}");
    store.heal();
    assert_eq!(read_file(&secrets, &store, "KEYSTORE").unwrap(), big(1), "old content after {allowed} writes");
    assert_eq!(store.keys(), keys_before, "nothing is left behind after {allowed} writes");
    // The list on disk still describes the old file and holds no marker of the failed attempt.
    let reloaded = Secrets::load(&path);
    assert_eq!(read_file(&reloaded, &store, "KEYSTORE").unwrap(), big(1));
  }

  // The same replacement works once the store does.
  secrets.set_bytes_in(&store, "KEYSTORE", "", "new.p12", &big(2)).unwrap();
  assert_eq!(read_file(&secrets, &store, "KEYSTORE").unwrap(), big(2));
  assert_eq!(read_file(&Secrets::load(&path), &store, "KEYSTORE").unwrap(), big(2));
}

/// A store that reports success but keeps nothing is caught by reading every piece back, and the old file stays.
#[test]
fn a_store_that_loses_writes_is_detected_before_the_switch() {
  let (_directory, path) = setup();
  let store = FaultyStore::new();
  let mut secrets = Secrets::load(&path);
  secrets.set_bytes_in(&store, "KEYSTORE", "", "old.p12", &big(1)).unwrap();
  let keys_before = store.keys();
  store.drop_writes.store(true, Ordering::SeqCst);
  assert!(secrets.set_bytes_in(&store, "KEYSTORE", "", "new.p12", &big(2)).is_err());
  store.heal();
  assert_eq!(read_file(&secrets, &store, "KEYSTORE").unwrap(), big(1));
  assert_eq!(store.keys(), keys_before);
}

/// Replacing a text value keeps the old one when the store refuses the write or loses it.
#[test]
fn a_failed_text_replacement_keeps_the_old_value() {
  let (_directory, path) = setup();
  let store = FaultyStore::new();
  let mut secrets = Secrets::load(&path);
  secrets.set_in(&store, "TOKEN", "", "old").unwrap();

  store.fail_after(0);
  assert!(secrets.set_in(&store, "TOKEN", "", "new").is_err());
  store.heal();
  assert_eq!(store.get("TOKEN").as_deref(), Some("old"));

  store.drop_writes.store(true, Ordering::SeqCst);
  assert!(secrets.set_in(&store, "TOKEN", "", "new").is_err());
  store.heal();
  assert_eq!(store.get("TOKEN").as_deref(), Some("old"));

  // A first value that fails leaves nothing behind and no list entry.
  store.fail_after(0);
  assert!(secrets.set_in(&store, "OTHER", "", "x").is_err());
  store.heal();
  assert!(store.get("OTHER").is_none());
  assert_eq!(Secrets::load(&path).items.len(), 1);
}

/// When the list cannot be saved, the new content is discarded and the old content and list stay as they were.
#[cfg(unix)]
#[test]
fn a_failed_list_write_keeps_the_old_content() {
  use std::os::unix::fs::PermissionsExt as _;
  let (directory, path) = setup();
  let store = FaultyStore::new();
  let mut secrets = Secrets::load(&path);
  secrets.set_bytes_in(&store, "KEYSTORE", "", "old.p12", &big(1)).unwrap();
  secrets.set_in(&store, "TOKEN", "", "old").unwrap();
  let keys_before = store.keys();

  // A folder that cannot be written makes every save fail, unless the tests run as a user that ignores permissions.
  fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o500)).unwrap();
  let writable = fs::File::create(directory.path().join("probe")).is_ok();
  if !writable {
    assert!(secrets.set_bytes_in(&store, "KEYSTORE", "", "new.p12", &big(2)).is_err());
    assert!(secrets.set_in(&store, "TOKEN", "", "new").is_err());
    assert!(secrets.rename_in(&store, "TOKEN", "RENAMED").is_err());
    assert!(secrets.remove_in(&store, "KEYSTORE").is_err());
    fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(read_file(&secrets, &store, "KEYSTORE").unwrap(), big(1));
    assert_eq!(store.get("TOKEN").as_deref(), Some("old"));
    assert_eq!(store.keys(), keys_before);
    assert_eq!(secrets.items.len(), 2);
  }
  fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700)).unwrap();
}

/// Items that a failed cleanup left behind are found through the marker and deleted by the next change.
#[test]
fn abandoned_items_are_cleaned_up_later() {
  let (_directory, path) = setup();
  let store = FaultyStore::new();
  let mut secrets = Secrets::load(&path);
  secrets.set_bytes_in(&store, "KEYSTORE", "", "old.p12", &big(1)).unwrap();
  let keys_before = store.keys();

  // The write fails halfway and the store cannot delete what was staged.
  store.fail_after(2);
  store.ignore_deletes.store(true, Ordering::SeqCst);
  assert!(secrets.set_bytes_in(&store, "KEYSTORE", "", "new.p12", &big(2)).is_err());
  store.heal();
  assert!(store.keys().len() > keys_before.len(), "staged items were left behind");
  assert_eq!(read_file(&secrets, &store, "KEYSTORE").unwrap(), big(1));

  // A restarted app reads the marker from the list and removes the leftovers; the old file is untouched.
  let mut restarted = Secrets::load(&path);
  restarted.clean_abandoned_in(&store);
  assert_eq!(store.keys(), keys_before);
  assert_eq!(read_file(&restarted, &store, "KEYSTORE").unwrap(), big(1));
}

/// A rename that fails while copying leaves the secret under its old name, readable, with no copies.
#[test]
fn a_failed_rename_keeps_the_old_name_and_content() {
  let (_directory, path) = setup();
  let store = FaultyStore::new();
  let mut secrets = Secrets::load(&path);
  secrets.set_bytes_in(&store, "KEYSTORE", "", "old.p12", &big(1)).unwrap();
  let keys_before = store.keys();
  for allowed in [0, 2] {
    store.fail_after(allowed);
    assert!(secrets.rename_in(&store, "KEYSTORE", "RENAMED").is_err());
    store.heal();
    assert_eq!(read_file(&secrets, &store, "KEYSTORE").unwrap(), big(1));
    assert_eq!(store.keys(), keys_before);
    assert_eq!(Secrets::load(&path).items[0].name, "KEYSTORE");
  }
  secrets.rename_in(&store, "KEYSTORE", "RENAMED").unwrap();
  assert_eq!(read_file(&Secrets::load(&path), &store, "RENAMED").unwrap(), big(1));
  assert!(read_file(&secrets, &store, "KEYSTORE").is_none());
}

/// A file stored by an earlier version (no generation, items `NAME#n`) stays readable, and replacing it removes its items.
#[test]
fn a_file_from_an_earlier_version_is_readable_and_replaceable() {
  use base64::{engine::general_purpose::STANDARD, Engine as _};
  let (_directory, path) = setup();
  let store = FaultyStore::new();
  let encoded = STANDARD.encode(big(1));
  let pieces: Vec<&str> = encoded.as_bytes().chunks(2000).map(|piece| std::str::from_utf8(piece).unwrap()).collect();
  for (index, piece) in pieces.iter().enumerate() {
    store.set(&format!("KEYSTORE#{index}"), piece).unwrap();
  }
  fs::write(&path, format!(r#"[{{"name": "KEYSTORE", "category": "", "file": "old.p12", "chunks": {}}}]"#, pieces.len())).unwrap();

  let mut secrets = Secrets::load(&path);
  assert_eq!(read_file(&secrets, &store, "KEYSTORE").unwrap(), big(1));
  secrets.set_bytes_in(&store, "KEYSTORE", "", "new.p12", &big(2)).unwrap();
  assert_eq!(read_file(&secrets, &store, "KEYSTORE").unwrap(), big(2));
  assert!(!store.keys().iter().any(|key| key.starts_with("KEYSTORE#") && !key.contains("#g")), "the old items are gone");
}

/// Switching a secret between text and file keeps the old content until the new one is committed.
#[test]
fn changing_between_text_and_file_keeps_the_old_content_on_failure() {
  let (_directory, path) = setup();
  let store = FaultyStore::new();
  let mut secrets = Secrets::load(&path);
  secrets.set_in(&store, "KEY", "", "text").unwrap();
  store.fail_after(1);
  assert!(secrets.set_bytes_in(&store, "KEY", "", "k.p12", &big(1)).is_err());
  store.heal();
  assert_eq!(store.get("KEY").as_deref(), Some("text"));
  secrets.set_bytes_in(&store, "KEY", "", "k.p12", &big(1)).unwrap();
  assert!(store.get("KEY").is_none(), "the text item goes after the file is committed");
  assert!(Path::new(&path).exists());
}
