use std::fs;
use ws_hosting::{is_secret_name, MemoryStore, SecretKind, Secrets, TokenStore as _};

/// Names must be usable as environment variables.
#[test]
fn secret_names_follow_environment_variable_rules() {
  assert!(is_secret_name("ANDROID_KEY_PASSWORD"));
  assert!(is_secret_name("_token2"));
  assert!(!is_secret_name(""));
  assert!(!is_secret_name("2FAST"));
  assert!(!is_secret_name("HAS SPACE"));
  assert!(!is_secret_name("A=B"));
}

/// A saved secret is listed, survives a reload, keeps its category and gives its value; removing it clears both.
#[test]
fn secrets_are_listed_stored_and_removed() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("secrets.json");
  let files = directory.path().join("files");
  let store = MemoryStore::default();
  let mut secrets = Secrets::load(&path);
  secrets.set_in(&store, "API_KEY", "android", "abc").unwrap();
  // Saving the same name again replaces the value without listing it twice.
  secrets.set_in(&store, "API_KEY", "android", "def").unwrap();
  let reloaded = Secrets::load(&path);
  assert_eq!(reloaded.items.len(), 1);
  assert_eq!(reloaded.items[0].category, "android");
  assert_eq!(reloaded.categories(), vec!["android".to_string()]);
  let values = secrets.values_in(&store, &files);
  assert_eq!((values[0].name.as_str(), values[0].value.as_str()), ("API_KEY", "def"));
  assert!(secrets.set_in(&store, "bad name", "", "x").is_err());
  assert!(secrets.set_in(&store, "EMPTY", "", "").is_err());
  assert!(secrets.set_in(&store, "MULTI", "", "a\nb").is_err());
  secrets.set_category("API_KEY", "ios").unwrap();
  assert_eq!(Secrets::load(&path).items[0].category, "ios");
  secrets.remove_in(&store, "API_KEY").unwrap();
  assert!(Secrets::load(&path).items.is_empty());
  assert!(secrets.values_in(&store, &files).is_empty());
}

/// A file larger than one Keychain item comes back byte for byte as a private copy whose path is the value.
#[test]
fn a_stored_file_comes_back_as_a_private_copy() {
  use std::os::unix::fs::PermissionsExt as _;
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("secrets.json");
  let files = directory.path().join("files");
  let source = directory.path().join("key.p12");
  let bytes: Vec<u8> = (0..9000u32).map(|n| (n * 7 % 256) as u8).collect();
  fs::write(&source, &bytes).unwrap();
  let store = MemoryStore::default();
  let mut secrets = Secrets::load(&path);
  secrets.set_file_in(&store, "KEYSTORE", "android", &source).unwrap();
  assert_eq!(secrets.items[0].kind, SecretKind::File { file_name: "key.p12".into() });
  let reloaded = Secrets::load(&path);
  let values = reloaded.values_in(&store, &files);
  assert!(values[0].value.ends_with("KEYSTORE/key.p12"));
  assert_eq!(fs::read(&values[0].value).unwrap(), bytes);
  assert_eq!(fs::metadata(&values[0].value).unwrap().permissions().mode() & 0o777, 0o600);
  // Replacing it with a text value leaves no piece behind.
  let mut reloaded = reloaded;
  reloaded.set_in(&store, "KEYSTORE", "android", "plain").unwrap();
  assert_eq!(reloaded.values_in(&store, &files)[0].value, "plain");
  assert!(store_has_no_pieces(&store));
}

/// No `NAME#n` item is left in the store.
fn store_has_no_pieces(store: &MemoryStore) -> bool {
  use ws_hosting::TokenStore as _;
  (0..10).all(|index| store.get(&format!("KEYSTORE#{index}")).is_none())
}

/// Renaming keeps the value, the category and a file's pieces under the new name, and refuses a name that is taken.
#[test]
fn a_renamed_secret_keeps_its_content_and_category() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("secrets.json");
  let source = directory.path().join("upload.p12");
  fs::write(&source, vec![7u8; 5000]).unwrap();
  let files = directory.path().join("files");
  let store = MemoryStore::default();
  let mut secrets = Secrets::load(&path);
  secrets.set_in(&store, "OLD_KEY", "android", "abc").unwrap();
  secrets.set_file_in(&store, "OLD_FILE", "android", &source).unwrap();
  secrets.set_in(&store, "TAKEN", "", "x").unwrap();
  secrets.rename_in(&store, "OLD_KEY", "NEW_KEY").unwrap();
  secrets.rename_in(&store, "OLD_FILE", "NEW_FILE").unwrap();
  assert!(secrets.rename_in(&store, "NEW_KEY", "TAKEN").is_err());
  assert!(secrets.rename_in(&store, "MISSING", "OTHER").is_err());
  assert!(secrets.rename_in(&store, "NEW_KEY", "bad name").is_err());
  let reloaded = Secrets::load(&path);
  let names: Vec<_> = reloaded.items.iter().map(|item| item.name.as_str()).collect();
  assert_eq!(names, ["NEW_KEY", "NEW_FILE", "TAKEN"]);
  assert_eq!(reloaded.items[0].category, "android");
  let values = reloaded.values_in(&store, &files);
  assert_eq!(values.iter().find(|entry| entry.name == "NEW_KEY").unwrap().value, "abc");
  assert_eq!(fs::read(&values.iter().find(|entry| entry.name == "NEW_FILE").unwrap().value).unwrap(), vec![7u8; 5000]);
  assert!(store.get("OLD_KEY").is_none());
}

/// Only the secrets that a grant covers reach a process, and nothing reaches an untrusted project.
#[test]
fn only_granted_secrets_reach_a_trusted_project() {
  use std::path::Path;
  use ws_hosting::{filter_granted_secrets, SecretEntry};
  use ws_storage::{Grant, ProcessKind, Trust};

  let entry = |name: &str| SecretEntry { name: name.into(), category: String::new(), value: "value".into() };
  let all = || vec![entry("A"), entry("B")];
  let root = Path::new("/work/app");

  let mut trust = Trust::default();
  trust.grant(Grant { secret: "A".into(), project: None, process: Some(ProcessKind::Agent) });
  assert!(filter_granted_secrets(all(), &trust, root, ProcessKind::Agent).is_empty(), "the project is not trusted");

  trust.trust(root);
  let names = |kind| filter_granted_secrets(all(), &trust, root, kind).into_iter().map(|entry| entry.name).collect::<Vec<_>>();
  assert_eq!(names(ProcessKind::Agent), ["A"]);
  assert!(names(ProcessKind::Shell).is_empty());
}

/// A description survives a new value, a rename and an encrypted export's bundle, and can be removed again.
#[test]
fn a_description_stays_with_its_secret() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("secrets.json");
  let store = MemoryStore::default();
  let mut secrets = Secrets::load(&path);
  secrets.set_in(&store, "API_KEY", "", "abc").unwrap();
  secrets.set_description("API_KEY", "  Signs\nthe releases  ").unwrap();
  secrets.set_in(&store, "API_KEY", "", "def").unwrap();
  secrets.rename_in(&store, "API_KEY", "SIGNING_KEY").unwrap();
  assert_eq!(Secrets::load(&path).items[0].description, "Signs the releases");
  assert!(secrets.set_description("MISSING", "x").is_err());

  let bundle = ws_hosting::secrets_transfer::to_bundle(&secrets.export_in(&store, &["SIGNING_KEY".to_string()]));
  let items = ws_hosting::secrets_transfer::parse(&bundle).unwrap();
  let mut imported = Secrets::load(&directory.path().join("other.json"));
  imported.import_in(&MemoryStore::default(), &items, false);
  assert_eq!(imported.items[0].description, "Signs the releases");

  secrets.set_description("SIGNING_KEY", "").unwrap();
  assert_eq!(Secrets::load(&path).items[0].description, "");
}

/// A list that was loaded before another writer's change does not undo it when it saves its own.
#[test]
fn an_older_copy_of_the_list_keeps_other_changes() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("secrets.json");
  let store = MemoryStore::default();
  let mut window = Secrets::load(&path);
  window.set_in(&store, "FIRST", "", "1").unwrap();
  let mut tool = Secrets::load(&path);
  tool.rename_in(&store, "FIRST", "RENAMED").unwrap();
  tool.set_description("RENAMED", "kept").unwrap();
  window.set_in(&store, "SECOND", "", "2").unwrap();
  let saved = Secrets::load(&path);
  let names: Vec<_> = saved.items.iter().map(|item| item.name.as_str()).collect();
  assert_eq!(names, ["RENAMED", "SECOND"]);
  assert_eq!(saved.items[0].description, "kept");
}

/// A store that refuses a long item, as the macOS Keychain's command line does.
#[derive(Default)]
struct ShortItems(MemoryStore);

impl ws_hosting::TokenStore for ShortItems {
  /// Read from the wrapped store.
  fn get(&self, key: &str) -> Option<String> {
    self.0.get(key)
  }

  /// Keep only what fits one item.
  fn set(&self, key: &str, token: &str) -> Result<(), String> {
    if token.len() > 2000 {
      return Err("too long".into());
    }
    self.0.set(key, token)
  }

  /// Delete from the wrapped store.
  fn delete(&self, key: &str) {
    self.0.delete(key);
  }
}

/// A long text value goes in pieces, stays a text through reload, rename and export, and leaves none behind when shortened.
#[test]
fn a_long_value_is_stored_in_pieces() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("secrets.json");
  let files = directory.path().join("files");
  let store = ShortItems::default();
  let long = "QUJD+/=\"".repeat(900);
  let mut secrets = Secrets::load(&path);
  secrets.set_in(&store, "CERTIFICATE", "", &long).unwrap();
  secrets.rename_in(&store, "CERTIFICATE", "CERT").unwrap();
  let reloaded = Secrets::load(&path);
  assert_eq!(reloaded.items[0].kind, SecretKind::Text);
  assert_eq!(reloaded.values_in(&store, &files)[0].value, long);
  let exported = reloaded.export_in(&store, &["CERT".to_string()]);
  assert_eq!(exported[0].content, ws_hosting::secrets_transfer::Content::Text(long));

  secrets.set_in(&store, "CERT", "", "short").unwrap();
  assert_eq!(Secrets::load(&path).values_in(&store, &files)[0].value, "short");
  assert!(store_has_no_pieces(&store.0));
}
