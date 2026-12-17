//! Secrets inside a backup archive: sealed under a password, restored byte for byte, and never readable without it.

use ws_hosting::{
  secrets_backup::{note_omitted, open_from, restore_from, seal_into},
  MemoryStore, SecretKind, Secrets, TokenStore,
};
use ws_storage::{Archive, SECRETS_SECTION};

/// A short text, a long text that is split into chunks, a file with binary content, and a secret with a description and a category.
fn sample(directory: &std::path::Path, store: &MemoryStore) -> (Secrets, String, Vec<u8>) {
  let mut secrets = Secrets::load(&directory.join("secrets.json"));
  let long: String = (0..400).map(|number| format!("line-{number:04}-")).collect();
  let bytes: Vec<u8> = (0..=255u8).chain([13, 10, 0, 255]).collect();
  let source = directory.join("key.p12");
  std::fs::write(&source, &bytes).unwrap();
  secrets.set_in(store, "SHORT", "", "one").unwrap();
  secrets.set_in(store, "LONG", "ci", &long).unwrap();
  secrets.set_file_in(store, "KEYSTORE", "android", &source).unwrap();
  secrets.set_description("SHORT", "the short one").unwrap();
  (secrets, long, bytes)
}

/// Text, long text and files are backed up, a scratch store is wiped, and the restore brings every secret back byte for byte.
#[test]
fn secrets_survive_a_backup_and_a_restore() {
  let directory = tempfile::tempdir().unwrap();
  let store = MemoryStore::default();
  let (secrets, long, bytes) = sample(directory.path(), &store);
  let mut archive = Archive::new("1", 1, Vec::new());
  let sealed = seal_into(&mut archive, &secrets, &store, "correct horse").unwrap();
  assert_eq!((sealed.included, sealed.unreadable.len()), (3, 0));
  assert!(archive.manifest.secrets_included && archive.verify().is_ok());
  let text = archive.to_text();
  assert!(!text.contains("SHORT") && !text.contains("KEYSTORE") && !text.contains("line-0001") && !text.contains("one"), "plain text leaked");
  let (other, empty) = (tempfile::tempdir().unwrap(), MemoryStore::default());
  let mut target = Secrets::load(&other.path().join("secrets.json"));
  let report = restore_from(&Archive::parse(&text).unwrap(), &mut target, &empty, "correct horse", false).unwrap();
  assert_eq!((report.added, report.replaced, report.skipped.len()), (3, 0, 0));
  let values = target.values_in(&empty, other.path());
  assert_eq!(values.iter().find(|entry| entry.name == "SHORT").unwrap().value, "one");
  assert_eq!(values.iter().find(|entry| entry.name == "LONG").unwrap().value, long);
  assert_eq!(target.file_bytes_in(&empty, "KEYSTORE").unwrap(), bytes);
  let short = target.items.iter().find(|item| item.name == "SHORT").unwrap();
  assert_eq!(short.description, "the short one");
  assert_eq!(target.items.iter().find(|item| item.name == "LONG").unwrap().category, "ci");
  assert!(
    matches!(&target.items.iter().find(|item| item.name == "KEYSTORE").unwrap().kind, SecretKind::File { file_name } if file_name == "key.p12")
  );
}

/// A wrong password opens nothing and the refusal says nothing about the content; existing secrets are kept unless replacing is asked for.
#[test]
fn a_wrong_password_reveals_nothing_and_conflicts_are_kept() {
  let directory = tempfile::tempdir().unwrap();
  let store = MemoryStore::default();
  let (secrets, _, _) = sample(directory.path(), &store);
  let mut archive = Archive::new("1", 1, Vec::new());
  seal_into(&mut archive, &secrets, &store, "correct horse").unwrap();
  let error = open_from(&archive, "wrong horse!").unwrap_err();
  assert!(!error.contains("SHORT") && !error.contains("LONG") && !error.contains("KEYSTORE"), "{error}");
  assert!(open_from(&archive, "").is_err());
  // A changed section is refused the same way, by the hash and by the seal.
  let mut value: serde_json::Value = serde_json::from_str(&archive.to_text()).unwrap();
  let body = value["sections"]["secrets"].as_str().unwrap().replace("\"data\": \"", "\"data\": \"AAAA");
  value["sections"]["secrets"] = body.into();
  let changed = Archive::parse(&value.to_string()).unwrap();
  assert!(!changed.verify().is_ok() && open_from(&changed, "correct horse").is_err());
  // Existing names stay unless replacing is asked for.
  let mut same = secrets.clone();
  let kept = restore_from(&archive, &mut same, &store, "correct horse", false).unwrap();
  assert_eq!((kept.added, kept.replaced, kept.skipped.len()), (0, 0, 3));
  let replaced = restore_from(&archive, &mut same, &store, "correct horse", true).unwrap();
  assert_eq!((replaced.added, replaced.replaced), (0, 3));
}

/// A secret without a value in the credential store is reported and does not stop the backup; the file lists a count and no name.
#[test]
fn a_secret_without_a_value_is_reported_not_fatal() {
  let directory = tempfile::tempdir().unwrap();
  let store = MemoryStore::default();
  let (secrets, _, _) = sample(directory.path(), &store);
  // The value of one secret disappears from the store.
  store.delete("SHORT");
  let mut archive = Archive::new("1", 1, Vec::new());
  let sealed = seal_into(&mut archive, &secrets, &store, "correct horse").unwrap();
  assert_eq!((sealed.included, sealed.unreadable.clone()), (2, vec!["SHORT".to_owned()]));
  assert!(!archive.to_text().contains("SHORT"));
  assert!(archive.manifest.notes.iter().any(|note| note.contains("1 secret")));
}

/// A short password is refused and leaves no secrets section; a backup without a password says that secrets are missing.
#[test]
fn no_password_means_no_secrets_section() {
  let directory = tempfile::tempdir().unwrap();
  let store = MemoryStore::default();
  let (secrets, _, _) = sample(directory.path(), &store);
  let mut archive = Archive::new("1", 1, Vec::new());
  assert!(seal_into(&mut archive, &secrets, &store, "short").is_err());
  assert!(archive.section(SECRETS_SECTION).is_none());
  note_omitted(&mut archive);
  assert!(!archive.manifest.secrets_included && archive.manifest.notes.iter().any(|note| note.contains("not included")));
  assert!(open_from(&archive, "correct horse").unwrap_err().contains("no secrets"));
  // An empty list gets a note and no section.
  let mut empty = Archive::new("1", 1, Vec::new());
  let none = Secrets::load(&directory.path().join("none.json"));
  assert_eq!(seal_into(&mut empty, &none, &store, "correct horse").unwrap().included, 0);
  assert!(empty.section(SECRETS_SECTION).is_none());
}
