use ws_hosting::{
  secrets_transfer::{parse, to_bundle, to_env, Content},
  MemoryStore, Secrets,
};

/// Builds a list with a plain value, a quoted value in a category and a file.
fn sample(directory: &std::path::Path, store: &MemoryStore) -> Secrets {
  let mut secrets = Secrets::load(&directory.join("secrets.json"));
  secrets.set_in(store, "PLAIN", "", "one").unwrap();
  secrets.set_in(store, "QUOTED", "android", "a\"b\\c d").unwrap();
  let source = directory.join("key.p12");
  std::fs::write(&source, [0u8, 1, 2, 255, 10, 13]).unwrap();
  secrets.set_file_in(store, "KEYSTORE", "android", &source).unwrap();
  secrets
}

/// A `.env` export keeps categories and escaped values, leaves files out and reads back the same text secrets.
#[test]
fn env_export_round_trips_text_secrets() {
  let directory = tempfile::tempdir().unwrap();
  let store = MemoryStore::default();
  let secrets = sample(directory.path(), &store);
  let names: Vec<String> = secrets.items.iter().map(|item| item.name.clone()).collect();
  let (text, files) = to_env(&secrets.export_in(&store, &names));
  assert_eq!(files, 1);
  assert!(text.contains("# [android]"));
  let items = parse(&text).unwrap();
  assert_eq!(items.len(), 2);
  assert_eq!((items[0].name.as_str(), items[0].category.as_str()), ("PLAIN", ""));
  assert_eq!(items[1].content, Content::Text("a\"b\\c d".into()));
  assert_eq!(items[1].category, "android");
}

/// A bundle carries files byte for byte, and an import into an empty list recreates every secret.
#[test]
fn bundle_round_trips_files_into_another_list() {
  let directory = tempfile::tempdir().unwrap();
  let store = MemoryStore::default();
  let secrets = sample(directory.path(), &store);
  let names: Vec<String> = secrets.items.iter().map(|item| item.name.clone()).collect();
  let bundle = to_bundle(&secrets.export_in(&store, &names));
  let other = tempfile::tempdir().unwrap();
  let target_store = MemoryStore::default();
  let mut target = Secrets::load(&other.path().join("secrets.json"));
  let report = target.import_in(&target_store, &parse(&bundle).unwrap(), false);
  assert_eq!((report.added, report.replaced, report.skipped.len()), (3, 0, 0));
  assert_eq!(target.file_bytes_in(&target_store, "KEYSTORE").unwrap(), vec![0u8, 1, 2, 255, 10, 13]);
}

/// Existing names are kept unless replacing is asked for, and unusable entries are reported instead of dropped silently.
#[test]
fn import_reports_conflicts_and_bad_entries() {
  let directory = tempfile::tempdir().unwrap();
  let store = MemoryStore::default();
  let mut secrets = Secrets::load(&directory.path().join("secrets.json"));
  secrets.set_in(&store, "A", "", "old").unwrap();
  let items = parse("export A='new'\nB=\nbad name=x\n# note\nC=3 # trailing\n").unwrap();
  assert_eq!(secrets.conflicts(&items), 1);
  let kept = secrets.clone().import_in(&store, &items, false);
  assert_eq!((kept.added, kept.replaced, kept.skipped.len()), (1, 0, 3));
  let replaced = secrets.import_in(&store, &items, true);
  // The first import went through a copy of the list; this one reads what it saved, so `C` exists by now.
  assert_eq!((replaced.added, replaced.replaced, replaced.skipped.len()), (0, 2, 2));
  assert_eq!(secrets.values_in(&store, directory.path()).iter().find(|entry| entry.name == "C").unwrap().value, "3");
}

/// A bundle cannot place its file outside the private folder through a crafted file name.
#[test]
fn imported_file_names_are_reduced_to_a_plain_name() {
  let directory = tempfile::tempdir().unwrap();
  let store = MemoryStore::default();
  let mut secrets = Secrets::load(&directory.path().join("secrets.json"));
  let bundle = r#"{"version":1,"secrets":[{"name":"F","category":"","file":"../../evil.sh","data":"AQID"}]}"#;
  secrets.import_in(&store, &parse(bundle).unwrap(), false);
  assert!(matches!(&secrets.items[0].kind, ws_hosting::SecretKind::File { file_name } if file_name == "evil.sh"));
}
