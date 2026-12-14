//! The encrypted export, the plain copies of file secrets and the lifetime of values held in memory.

use std::time::Duration;
use ws_hosting::{
  secrets_transfer::parse,
  secrets_vault::{is_sealed, open, seal},
  MemoryStore, SecretEntry, Secrets, ValueCache,
};

/// A bundle with one secret.
const BUNDLE: &str = r#"{"version":1,"secrets":[{"name":"TOKEN","category":"","value":"s3cret-value"}]}"#;

/// What is sealed under a password comes back with it, and nothing of it is readable in between.
#[test]
fn an_encrypted_export_opens_with_its_password_only() {
  let sealed = seal(BUNDLE, "correct horse").unwrap();
  assert!(is_sealed(&sealed));
  assert!(!sealed.contains("s3cret-value") && !sealed.contains("TOKEN"));
  assert!(parse(&sealed).unwrap_err().contains("password"));
  assert!(open(&sealed, "wrong horse!").is_err());
  assert_eq!(open(&sealed, "correct horse").unwrap(), BUNDLE);
  // A new salt and nonce every time.
  assert_ne!(seal(BUNDLE, "correct horse").unwrap(), sealed);
}

/// A short password is refused, and so is a file whose content or cost parameters were edited.
#[test]
fn weak_passwords_and_changed_files_are_refused() {
  assert!(seal(BUNDLE, "short").is_err());
  let sealed = seal(BUNDLE, "correct horse").unwrap();
  let mut value: serde_json::Value = serde_json::from_str(&sealed).unwrap();
  value["encrypted"]["passes"] = 4.into();
  assert!(open(&value.to_string(), "correct horse").is_err());
  value["encrypted"]["passes"] = 3.into();
  value["encrypted"]["memory"] = 4_000_000_u32.into();
  assert!(open(&value.to_string(), "correct horse").is_err(), "a huge cost must not be attempted");
  value["encrypted"]["memory"] = serde_json::from_str::<serde_json::Value>(&sealed).unwrap()["encrypted"]["memory"].clone();
  let data = value["data"].as_str().unwrap().replacen(|c: char| c.is_ascii_alphabetic(), "0", 1);
  value["data"] = data.into();
  assert!(open(&value.to_string(), "correct horse").is_err());
}

/// The plain copy of a file secret is private, never follows a planted link, and goes away with the secret.
#[cfg(unix)]
#[test]
fn file_copies_are_private_and_cleaned_up() {
  use std::os::unix::fs::PermissionsExt as _;

  let directory = tempfile::tempdir().unwrap();
  let store = MemoryStore::default();
  let mut secrets = Secrets::load(&directory.path().join("secrets.json"));
  let source = directory.path().join("key.p12");
  std::fs::write(&source, b"key bytes").unwrap();
  secrets.set_file_in(&store, "KEY", "", &source).unwrap();
  let files = directory.path().join("secret-files");
  let outside = directory.path().join("outside");
  std::fs::write(&outside, b"untouched").unwrap();
  std::fs::create_dir_all(files.join("KEY")).unwrap();
  std::os::unix::fs::symlink(&outside, files.join("KEY/key.p12")).unwrap();
  let values = secrets.values_in(&store, &files);
  let copy = std::path::PathBuf::from(&values[0].value);
  assert_eq!(std::fs::read(&outside).unwrap(), b"untouched");
  assert_eq!(std::fs::read(&copy).unwrap(), b"key bytes");
  assert_eq!(std::fs::metadata(&copy).unwrap().permissions().mode() & 0o777, 0o600);
  assert_eq!(std::fs::metadata(copy.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
  secrets.remove_in(&store, "KEY").unwrap();
  assert!(!copy.exists());
}

/// Held values are reused, then read again after their lifetime or when the list file changes.
#[test]
fn held_values_expire_and_follow_the_list_file() {
  let directory = tempfile::tempdir().unwrap();
  let list = directory.path().join("secrets.json");
  std::fs::write(&list, "[]").unwrap();
  let value = |text: &str| vec![SecretEntry { name: "A".into(), category: String::new(), value: text.into() }];

  let mut cache = ValueCache::new(Duration::from_secs(60));
  assert_eq!(cache.get_or_read(&list, || value("first")), value("first"));
  assert_eq!(cache.get_or_read(&list, || value("second")), value("first"));
  std::fs::write(&list, r#"["A"]"#).unwrap();
  assert_eq!(cache.get_or_read(&list, || value("third")), value("third"));

  let mut brief = ValueCache::new(Duration::ZERO);
  brief.get_or_read(&list, || value("gone"));
  brief.forget_expired();
  assert!(brief.is_empty());
}

/// A link planted where the folder of a copy belongs is not followed: nothing is written or removed where it points.
#[cfg(unix)]
#[test]
fn a_linked_copy_folder_is_replaced_not_followed() {
  let directory = tempfile::tempdir().unwrap();
  let store = MemoryStore::default();
  let mut secrets = Secrets::load(&directory.path().join("secrets.json"));
  let source = directory.path().join("key.p12");
  std::fs::write(&source, b"key bytes").unwrap();
  secrets.set_file_in(&store, "KEY", "", &source).unwrap();
  let outside = directory.path().join("outside");
  std::fs::create_dir(&outside).unwrap();
  std::fs::write(outside.join("keep.txt"), b"keep me").unwrap();
  let files = directory.path().join("secret-files");
  std::fs::create_dir(&files).unwrap();
  std::os::unix::fs::symlink(&outside, files.join("KEY")).unwrap();
  let values = secrets.values_in(&store, &files);
  assert_eq!(std::fs::read(outside.join("keep.txt")).unwrap(), b"keep me");
  assert!(!outside.join("key.p12").exists());
  assert_eq!(std::fs::read(&values[0].value).unwrap(), b"key bytes");
}
