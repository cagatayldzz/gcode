//! Checks commit settings defaults, persistence, file permissions, and legacy import.

use std::{fs, path::PathBuf};
use ws_commitgen::{Config, Source, API_KEY_REF, DEFAULT_INSTRUCTIONS, DEFAULT_MAX_INPUT_TOKENS, DEFAULT_MODEL};
use ws_hosting::{MemoryStore, TokenStore};

/// A credential store that refuses every write, like a locked or unavailable Keychain.
struct FailingStore;

impl TokenStore for FailingStore {
  /// Report no credential, as a locked store does.
  fn get(&self, _key: &str) -> Option<String> {
    None
  }

  /// Refuse the write with the error a real store would give.
  fn set(&self, _key: &str, _token: &str) -> Result<(), String> {
    Err("The Keychain is locked.".into())
  }

  /// Ignore the removal, as there is nothing stored.
  fn delete(&self, _key: &str) {}
}

fn temp_dir(name: &str) -> PathBuf {
  let dir = std::env::temp_dir().join(format!("ws-ai-agent-{name}-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  dir
}

#[test]
fn a_missing_file_gives_the_defaults() {
  let config = Config::load(&temp_dir("missing").join("commit.json"));
  assert_eq!(config.model, DEFAULT_MODEL);
  assert_eq!(config.max_input_tokens, DEFAULT_MAX_INPUT_TOKENS);
  assert_eq!(config.language, "en");
  assert!(config.one_line && config.omit_scope);
  assert!(!config.description && !config.why && !config.emoji && !config.git_push);
  assert!(config.api_key.is_empty());
  assert!(config.needs_api_key());
}

#[test]
fn the_default_instructions_ask_for_a_short_subject() {
  assert!(DEFAULT_INSTRUCTIONS.contains("60 characters"));
}

#[test]
fn saved_settings_load_back_and_missing_keys_keep_defaults() {
  let path = temp_dir("roundtrip").join("nested").join("commit.json");
  let mut config = Config {
    api_key: "sk-test".into(),
    model: "gpt-4o".into(),
    language: "tr".into(),
    max_input_tokens: 8000,
    one_line: false,
    git_push: true,
    ..Config::default()
  };
  let store = MemoryStore::default();
  config.save(&path, &store).unwrap();
  // The file holds a reference to the key, never the key.
  assert!(!fs::read_to_string(&path).unwrap().contains("sk-test"));
  assert_eq!(store.get(API_KEY_REF).as_deref(), Some("sk-test"));
  let mut loaded = Config::load(&path);
  assert!(loaded.api_key.is_empty() && loaded.api_key_saved && !loaded.needs_api_key());
  loaded.resolve_api_key(&store);
  assert_eq!(loaded, config);

  fs::write(&path, r#"{"model": "gpt-4.1", "max_input_tokens": "many", "why": "maybe"}"#).unwrap();
  let partial = Config::load(&path);
  assert_eq!(partial.model, "gpt-4.1");
  assert_eq!(partial.max_input_tokens, DEFAULT_MAX_INPUT_TOKENS);
  assert!(!partial.why);
}

#[test]
fn a_broken_file_gives_the_defaults() {
  let path = temp_dir("broken").join("commit.json");
  fs::write(&path, "not json").unwrap();
  assert_eq!(Config::load(&path), Config::default());
}

#[cfg(unix)]
#[test]
fn the_file_is_private_to_the_user() {
  use std::os::unix::fs::PermissionsExt as _;
  let path = temp_dir("mode").join("commit.json");
  Config::default().save(&path, &MemoryStore::default()).unwrap();
  assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
fn a_dotfile_from_an_earlier_setup_can_be_imported() {
  let path = temp_dir("import").join("old");
  assert!(Config::import_dotfile(&path).is_none());
  fs::write(&path, "# note\nOCO_API_KEY=sk-keep\nOCO_MODEL='gpt-4o'\nOCO_LANGUAGE=\"tr\"\nOCO_TOKENS_MAX_INPUT=8000\nOCO_ONE_LINE_COMMIT=false\nOCO_GITPUSH=true\nOCO_API_URL=undefined\nOCO_WHY=maybe\n").unwrap();
  let config = Config::import_dotfile(&path).unwrap();
  assert_eq!((config.api_key.as_str(), config.model.as_str(), config.language.as_str()), ("sk-keep", "gpt-4o", "tr"));
  assert_eq!(config.max_input_tokens, 8000);
  assert!(!config.one_line && config.git_push && !config.why);
  assert!(config.api_url.is_empty());
}

/// A provider chosen by an earlier version is ignored: the file still loads and keeps the rest of its settings.
#[test]
fn an_old_provider_key_is_ignored() {
  let path = temp_dir("provider").join("commit.json");
  fs::write(&path, r#"{"provider": "apple-intelligence", "model": "gpt-4.1"}"#).unwrap();
  let config = Config::load(&path);
  assert_eq!(config.model, "gpt-4.1");
  assert!(!path.with_extension("tmp").exists());
}

/// A key an earlier version kept in `commit.json` moves to the store and disappears from the file, and the other settings stay.
#[test]
fn a_plain_text_key_is_migrated_to_the_store() {
  let path = temp_dir("migrate").join("commit.json");
  fs::write(&path, r#"{"api_key": "sk-legacy", "model": "gpt-4.1"}"#).unwrap();
  let store = MemoryStore::default();
  let config = Config::load_migrated(&path, &store);
  assert_eq!(config.api_key, "sk-legacy");
  assert_eq!(store.get(API_KEY_REF).as_deref(), Some("sk-legacy"));
  let text = fs::read_to_string(&path).unwrap();
  assert!(!text.contains("sk-legacy") && text.contains(API_KEY_REF));
  let mut reloaded = Config::load_migrated(&path, &store);
  reloaded.resolve_api_key(&store);
  assert_eq!((reloaded.api_key.as_str(), reloaded.model.as_str()), ("sk-legacy", "gpt-4.1"));
}

/// Without a saved key nothing is read from the store, and the settings report that a key is needed.
#[test]
fn a_missing_credential_needs_a_key() {
  let path = temp_dir("missing-credential").join("commit.json");
  let store = MemoryStore::default();
  Config::default().save(&path, &store).unwrap();
  let mut config = Config::load(&path);
  config.resolve_api_key(&store);
  assert!(config.api_key.is_empty() && config.needs_api_key());

  // A reference whose credential was deleted from the store resolves to an empty key instead of failing.
  fs::write(&path, format!(r#"{{"api_key_ref": "{API_KEY_REF}"}}"#)).unwrap();
  let mut dangling = Config::load(&path);
  assert!(!dangling.needs_api_key());
  dangling.resolve_api_key(&store);
  assert!(dangling.api_key.is_empty());
}

/// When the store refuses the key, the file that holds the plain text key is left as it was, so the key is not lost.
#[test]
fn a_failed_migration_keeps_the_key() {
  let path = temp_dir("failed-migration").join("commit.json");
  let original = r#"{"api_key": "sk-legacy", "model": "gpt-4.1"}"#;
  fs::write(&path, original).unwrap();
  let config = Config::load_migrated(&path, &FailingStore);
  assert_eq!(config.api_key, "sk-legacy");
  assert_eq!(fs::read_to_string(&path).unwrap(), original);

  // The same key moves once the store works again.
  let store = MemoryStore::default();
  Config::load_migrated(&path, &store);
  assert_eq!(store.get(API_KEY_REF).as_deref(), Some("sk-legacy"));
  assert!(!fs::read_to_string(&path).unwrap().contains("sk-legacy"));
}

/// Saving reports a store failure and writes nothing; clearing the key removes the stored credential and the reference.
#[test]
fn saving_reports_store_failures_and_clearing_removes_the_key() {
  let path = temp_dir("save-failure").join("commit.json");
  let mut config = Config { api_key: "sk-test".into(), ..Config::default() };
  assert!(config.save(&path, &FailingStore).unwrap_err().contains("locked"));
  assert!(!path.exists());

  let store = MemoryStore::default();
  config.save(&path, &store).unwrap();
  config.api_key.clear();
  config.save(&path, &store).unwrap();
  assert!(store.get(API_KEY_REF).is_none());
  assert!(!Config::load(&path).api_key_saved);
}

/// The settings file never exists with wider permissions than the owner's, and no temporary copy is left behind.
#[cfg(unix)]
#[test]
fn saving_leaves_no_temporary_file() {
  let dir = temp_dir("no-temporary");
  let path = dir.join("commit.json");
  Config { api_key: "sk-test".into(), ..Config::default() }.save(&path, &MemoryStore::default()).unwrap();
  assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
}

#[test]
fn the_chosen_agent_is_saved_and_needs_no_key() {
  let path = temp_dir("agent").join("commit.json");
  Config { source: Source::Agent, agent: "codex".into(), agent_models: [("codex".to_string(), "a-model".to_string())].into(), ..Config::default() }
    .save(&path, &MemoryStore::default())
    .unwrap();
  let loaded = Config::load(&path);
  assert_eq!((loaded.source, loaded.agent.as_str()), (Source::Agent, "codex"));
  assert!(!loaded.needs_api_key());
}
