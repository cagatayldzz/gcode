//! Secrets inside a backup archive: sealed under a password, restored byte for byte, and never readable without it.

use ws_hosting::{
  secrets_backup::{
    assess_password, forget_snapshot_key, note_omitted, open_from, preview_from, restore_from, seal_into, snapshot_to, undo_from, SecretConflict,
    Strength,
  },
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
  // The space and the mark are not in base64, so the sealed text cannot contain this value by chance.
  secrets.set_in(store, "SHORT", "", "one value!").unwrap();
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
  let sealed = seal_into(&mut archive, &secrets, &store, "correct horse", false).unwrap();
  assert_eq!((sealed.included, sealed.unreadable.len()), (3, 0));
  assert!(archive.manifest.secrets_included && archive.verify().is_ok());
  let text = archive.to_text();
  assert!(!text.contains("SHORT") && !text.contains("KEYSTORE") && !text.contains("line-0001") && !text.contains("one value!"), "plain text leaked");
  let (other, empty) = (tempfile::tempdir().unwrap(), MemoryStore::default());
  let mut target = Secrets::load(&other.path().join("secrets.json"));
  let report = restore_from(&Archive::parse(&text).unwrap(), &mut target, &empty, "correct horse", SecretConflict::Keep).unwrap().report;
  assert_eq!((report.added, report.replaced, report.skipped.len()), (3, 0, 0));
  let values = target.values_in(&empty, other.path());
  assert_eq!(values.iter().find(|entry| entry.name == "SHORT").unwrap().value, "one value!");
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
  seal_into(&mut archive, &secrets, &store, "correct horse", false).unwrap();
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
  let kept = restore_from(&archive, &mut same, &store, "correct horse", SecretConflict::Keep).unwrap().report;
  assert_eq!((kept.added, kept.replaced, kept.skipped.len()), (0, 0, 3));
  let replaced = restore_from(&archive, &mut same, &store, "correct horse", SecretConflict::Replace).unwrap().report;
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
  let sealed = seal_into(&mut archive, &secrets, &store, "correct horse", false).unwrap();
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
  assert!(seal_into(&mut archive, &secrets, &store, "short", false).is_err());
  assert!(archive.section(SECRETS_SECTION).is_none());
  note_omitted(&mut archive);
  assert!(!archive.manifest.secrets_included && archive.manifest.notes.iter().any(|note| note.contains("not included")));
  assert!(open_from(&archive, "correct horse").unwrap_err().contains("no secrets"));
  // An empty list gets a note and no section.
  let mut empty = Archive::new("1", 1, Vec::new());
  let none = Secrets::load(&directory.path().join("none.json"));
  assert_eq!(seal_into(&mut empty, &none, &store, "correct horse", false).unwrap().included, 0);
  assert!(empty.section(SECRETS_SECTION).is_none());
}

/// Weak passwords are named as weak with advice; the usual good ones pass.
#[test]
fn passwords_are_assessed_and_weak_ones_refused() {
  for weak in ["short", "password123456", "aaaaaaaaaaaa", "abcdefghij", "1234567890"] {
    assert_eq!(assess_password(weak).strength, Strength::Weak, "{weak}");
  }
  assert_eq!(assess_password("correct horse").strength, Strength::Fair);
  assert_eq!(assess_password("correct horse battery staple").strength, Strength::Strong);
  assert_eq!(assess_password("Tr0ub4dor&3x!").strength, Strength::Strong);
  assert!(!assess_password("short").hint.is_empty());
  let directory = tempfile::tempdir().unwrap();
  let store = MemoryStore::default();
  let (secrets, _, _) = sample(directory.path(), &store);
  let mut archive = Archive::new("1", 1, Vec::new());
  assert!(seal_into(&mut archive, &secrets, &store, "password123456", false).unwrap_err().contains("too weak"));
  assert!(archive.section(SECRETS_SECTION).is_none());
}

/// A recovery key opens the backup as well as the password does, however it was written down, and nothing else does.
#[test]
fn a_recovery_key_opens_the_backup_too() {
  let directory = tempfile::tempdir().unwrap();
  let store = MemoryStore::default();
  let (secrets, long, _) = sample(directory.path(), &store);
  let mut archive = Archive::new("1", 1, Vec::new());
  let sealed = seal_into(&mut archive, &secrets, &store, "correct horse", true).unwrap();
  let key = sealed.recovery_key.unwrap();
  assert_eq!(key.len(), 23);
  assert!(key.split('-').all(|group| group.len() == 5));
  assert!(archive.verify().is_ok());
  let text = archive.to_text();
  assert!(!text.contains(&key) && !text.contains("correct horse") && !text.contains("SHORT"));
  for secret in ["correct horse", &key, &key.to_lowercase(), &key.replace('-', " ")] {
    let items = open_from(&archive, secret).unwrap();
    assert_eq!(items.len(), 3, "{secret}");
  }
  let items = open_from(&archive, "correct horse").unwrap();
  assert!(items
    .iter()
    .any(|item| item.name == "LONG" && matches!(&item.content, ws_hosting::secrets_transfer::Content::Text(value) if *value == long)));
  assert!(open_from(&archive, "wrong horse!").is_err());
  assert!(open_from(&archive, "AAAAA-AAAAA-AAAAA-AAAAA").is_err());
  // Two backups never share a key.
  let mut other = Archive::new("1", 1, Vec::new());
  assert_ne!(seal_into(&mut other, &secrets, &store, "correct horse", true).unwrap().recovery_key.unwrap(), key);
}

/// The preview lists the names that exist here; a rename keeps both secrets and never takes a name that is used.
#[test]
fn conflicts_are_previewed_and_can_be_kept_replaced_or_renamed() {
  let directory = tempfile::tempdir().unwrap();
  let store = MemoryStore::default();
  let (secrets, _, _) = sample(directory.path(), &store);
  let mut archive = Archive::new("1", 1, Vec::new());
  seal_into(&mut archive, &secrets, &store, "correct horse", false).unwrap();
  let other = tempfile::tempdir().unwrap();
  let other_store = MemoryStore::default();
  let mut target = Secrets::load(&other.path().join("secrets.json"));
  target.set_in(&other_store, "SHORT", "", "mine").unwrap();
  target.set_in(&other_store, "SHORT_RESTORED", "", "taken").unwrap();
  let preview = preview_from(&archive, &target, "correct horse").unwrap();
  assert_eq!((preview.total, preview.conflicts.clone()), (3, vec!["SHORT".to_owned()]));
  assert!(target.items.len() == 2, "a preview stores nothing");
  let done = restore_from(&archive, &mut target, &other_store, "correct horse", SecretConflict::Rename).unwrap();
  assert_eq!(done.renamed, vec![("SHORT".to_owned(), "SHORT_RESTORED_2".to_owned())]);
  let values = target.values_in(&other_store, other.path());
  let value = |name: &str| values.iter().find(|entry| entry.name == name).unwrap().value.clone();
  assert_eq!((value("SHORT"), value("SHORT_RESTORED"), value("SHORT_RESTORED_2")), ("mine".into(), "taken".into(), "one value!".into()));
}

/// The secrets of a restore point are sealed under a key that is only in the key store; undo brings the old values back and removes what
/// the restore added.
#[test]
fn a_restore_point_seals_the_secrets_and_undo_brings_them_back() {
  let directory = tempfile::tempdir().unwrap();
  let (store, keys) = (MemoryStore::default(), MemoryStore::default());
  let (mut secrets, _, bytes) = sample(directory.path(), &store);
  let point = tempfile::tempdir().unwrap();
  snapshot_to(point.path(), "p1", &secrets, &store, &keys).unwrap();
  let file = std::fs::read_to_string(point.path().join("secrets.sealed")).unwrap();
  assert!(!file.contains("SHORT") && !file.contains("one value!"));
  assert!(keys.get("p1").is_some());
  // The restore replaces a value and adds a secret.
  secrets.set_in(&store, "SHORT", "", "changed").unwrap();
  secrets.set_in(&store, "ADDED", "", "new").unwrap();
  let restored = undo_from(point.path(), "p1", &mut secrets, &store, &keys).unwrap();
  assert_eq!(restored, 3);
  let values = secrets.values_in(&store, directory.path());
  assert_eq!(values.iter().find(|entry| entry.name == "SHORT").unwrap().value, "one value!");
  assert!(!secrets.items.iter().any(|item| item.name == "ADDED"));
  assert_eq!(secrets.file_bytes_in(&store, "KEYSTORE").unwrap(), bytes);
  // Without the key nothing opens.
  forget_snapshot_key("p1", &keys);
  assert!(undo_from(point.path(), "p1", &mut secrets, &store, &keys).unwrap_err().contains("key"));
}
