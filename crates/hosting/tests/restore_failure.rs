//! A restore that fails while it writes the secrets puts everything back: the files of the restore point and the secrets of the machine.

use std::{
  fs,
  sync::atomic::{AtomicUsize, Ordering},
};
use ws_hosting::{
  backup::{create, restore, CreateArgs, Environment, OnConflict, RestoreArgs},
  MemoryStore, Secrets, TokenStore,
};

/// A store that works for a number of writes and then fails every one, like a Keychain that locks halfway.
struct Flaky {
  inner: MemoryStore,
  writes_left: AtomicUsize,
}

impl TokenStore for Flaky {
  /// Reads from the real contents.
  fn get(&self, key: &str) -> Option<String> {
    self.inner.get(key)
  }

  /// Writes until the allowance is used up, then fails.
  fn set(&self, key: &str, token: &str) -> Result<(), String> {
    if self.writes_left.load(Ordering::SeqCst) == 0 {
      return Err("The credential store is locked.".into());
    }
    self.writes_left.fetch_sub(1, Ordering::SeqCst);
    self.inner.set(key, token)
  }

  /// Deletes from the real contents.
  fn delete(&self, key: &str) {
    self.inner.delete(key);
  }
}

/// The environment of a machine whose data folder is `data`.
fn env<'a>(data: &tempfile::TempDir, store: &'a dyn TokenStore, points: &'a dyn TokenStore, now: u64) -> Environment<'a> {
  Environment { data_dir: data.path().to_path_buf(), home: data.path().to_path_buf(), store, points, now }
}

/// The secrets cannot be written halfway: the preferences, the existing secret and the list of secrets are as they were.
#[test]
fn a_failure_while_restoring_secrets_puts_everything_back() {
  let (source, target, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
  let (source_store, points) = (MemoryStore::default(), MemoryStore::default());
  fs::write(source.path().join("preferences.json"), r#"{"theme":"dark"}"#).unwrap();
  let mut secrets = Secrets::load(&source.path().join("secrets.json"));
  for name in ["ALPHA", "BETA", "GAMMA"] {
    secrets.set_in(&source_store, name, "", &format!("value-of-{name}")).unwrap();
  }
  let file = out.path().join("backup.json");
  create(
    &env(&source, &source_store, &points, 10),
    &CreateArgs { output: Some(file.clone()), include_secrets: true, ..CreateArgs::default() },
    Some("long unusual phrase 9"),
  )
  .unwrap();
  // The target has its own preferences and one secret.
  fs::write(target.path().join("preferences.json"), r#"{"theme":"light"}"#).unwrap();
  let flaky = Flaky { inner: MemoryStore::default(), writes_left: AtomicUsize::new(1_000) };
  let mut mine = Secrets::load(&target.path().join("secrets.json"));
  mine.set_in(&flaky, "EXISTING", "", "old-value").unwrap();
  let list_before = fs::read_to_string(target.path().join("secrets.json")).unwrap();
  // The store accepts one more write (the snapshot may need none) and then fails.
  flaky.writes_left.store(1, Ordering::SeqCst);
  let args = RestoreArgs { on_conflict: OnConflict::Replace, ..RestoreArgs::default() };
  let error = restore(&env(&target, &flaky, &points, 20), &file, &args, Some("long unusual phrase 9")).unwrap_err();
  assert!(error.contains("put back") || error.contains("locked"), "{error}");
  assert!(fs::read_to_string(target.path().join("preferences.json")).unwrap().contains("light"), "the preferences were not put back");
  assert_eq!(fs::read_to_string(target.path().join("secrets.json")).unwrap(), list_before, "the list of secrets changed");
  assert_eq!(flaky.get("secret:EXISTING").or_else(|| flaky.get("EXISTING")).as_deref(), Some("old-value"));
  for name in ["ALPHA", "BETA", "GAMMA"] {
    assert!(flaky.get(name).is_none() && flaky.get(&format!("secret:{name}")).is_none(), "{name} was left behind");
  }
}
