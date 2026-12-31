//! Stores commit-message settings and imports preferences from an older project setup.

use serde_json::{json, Map, Value};
use std::{
  collections::BTreeMap,
  fs,
  path::{Path, PathBuf},
};
use ws_hosting::TokenStore;

/// The name the API key has in the credential store; `commit.json` holds only this reference, never the key.
pub const API_KEY_REF: &str = "commit:api-key";

pub const DEFAULT_MODEL: &str = "gpt-4o-mini";
pub const DEFAULT_MAX_INPUT_TOKENS: u32 = 32_000;
pub const DEFAULT_LANGUAGE: &str = "en";

/// What the model is told besides the built-in rules, until the user writes their own.
pub const DEFAULT_INSTRUCTIONS: &str =
  "Write a short subject of at most 60 characters that names only the main change. No filler such as for better user experience.";

/// The models the settings offer; any other model already in the file is kept and shown too.
pub const MODELS: [&str; 5] = ["gpt-4o-mini", "gpt-4o", "gpt-4.1-mini", "gpt-4.1", "o4-mini"];

/// The sizes of diff sent in one request, in tokens.
pub const TOKEN_LIMITS: [u32; 6] = [4_000, 8_000, 16_000, 32_000, 64_000, 128_000];

/// `(code, name)` of the languages the settings offer.
pub const LANGUAGES: [(&str, &str); 10] = [
  ("en", "English"),
  ("tr", "Türkçe"),
  ("de", "Deutsch"),
  ("fr", "Français"),
  ("es", "Español"),
  ("pt", "Português"),
  ("it", "Italiano"),
  ("ru", "Русский"),
  ("ja", "日本語"),
  ("zh_CN", "简体中文"),
];

/// Who writes the message.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
  /// A chat service, reached with an API key.
  #[default]
  Api,
  /// An AI agent installed and signed in on this computer.
  Agent,
}

/// The commit message settings, kept in one JSON file in the data directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
  /// Who writes the message.
  pub source: Source,
  /// The id of the agent that writes it; empty for the app's default agent.
  pub agent: String,
  /// The model each agent writes with, by the agent's id; an agent without one writes with its default. It is kept per agent
  /// because a model's name means nothing to another program.
  pub agent_models: BTreeMap<String, String>,
  /// The API key; empty when none is set or while it has not been read from the credential store yet (see
  /// [`Config::resolve_api_key`]). It is never written to `commit.json`.
  pub api_key: String,
  /// A key is kept in the credential store under [`API_KEY_REF`], whether or not it has been read into `api_key` yet.
  pub api_key_saved: bool,
  /// The base URL of an OpenAI-compatible API; empty for OpenAI.
  pub api_url: String,
  pub model: String,
  /// The largest diff sent in one request, in tokens.
  pub max_input_tokens: u32,
  /// Read a diff over the limit in parts, with several requests, instead of compacting it into one.
  pub deep_analysis: bool,
  pub language: String,
  /// One line, no body.
  pub one_line: bool,
  /// Add a description after the subject.
  pub description: bool,
  /// Explain why the change was made.
  pub why: bool,
  /// Start the subject with a GitMoji.
  pub emoji: bool,
  /// Leave the scope out of `type(scope):`.
  pub omit_scope: bool,
  /// Push after the commit.
  pub git_push: bool,
}

impl Default for Config {
  /// Supply the defaults used for a new profile and for missing settings.
  fn default() -> Self {
    Self {
      source: Source::Api,
      agent: String::new(),
      agent_models: BTreeMap::new(),
      api_key: String::new(),
      api_key_saved: false,
      api_url: String::new(),
      model: DEFAULT_MODEL.into(),
      max_input_tokens: DEFAULT_MAX_INPUT_TOKENS,
      deep_analysis: false,
      language: DEFAULT_LANGUAGE.into(),
      one_line: true,
      description: false,
      why: false,
      emoji: false,
      omit_scope: true,
      git_push: false,
    }
  }
}

/// `commit.json` in the data directory.
pub fn config_path() -> PathBuf {
  ws_storage::data_file(&ws_storage::data_dir(), "commit.json")
}

/// Read an optional string from the JSON settings object.
fn text(map: &Map<String, Value>, key: &str) -> Option<String> {
  map.get(key).and_then(Value::as_str).filter(|value| !value.is_empty()).map(str::to_owned)
}

/// Use the supplied default when a setting is missing or has the wrong JSON type.
fn flag(map: &Map<String, Value>, key: &str, default: bool) -> bool {
  map.get(key).and_then(Value::as_bool).unwrap_or(default)
}

impl Config {
  /// Tell the settings form whether the service needs a credential that is not set yet.
  pub fn needs_api_key(&self) -> bool {
    self.source == Source::Api && self.api_key.is_empty() && !self.api_key_saved && self.api_url.is_empty()
  }

  /// Reads the key from the credential store into `api_key` when one is saved and it has not been read yet. This starts a
  /// system program, so call it on demand (opening the settings, generating a message), never while the application starts.
  pub fn resolve_api_key(&mut self, store: &dyn TokenStore) {
    if self.api_key.is_empty() && self.api_key_saved {
      self.api_key = store.get(API_KEY_REF).unwrap_or_default();
    }
  }

  /// Reads the file; a missing or unreadable one gives the defaults, and a key that is not there keeps its default.
  ///
  /// A `commit.json` written by an earlier version holds the key itself (`api_key`); it is returned in `api_key` so
  /// [`Config::load_migrated`] can move it. A current file holds only a reference, which sets `api_key_saved`.
  pub fn load(path: &Path) -> Self {
    let mut config = Self::default();
    let Some(Value::Object(map)) = fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()) else { return config };
    let map = ws_storage::migrate(path, &ws_storage::COMMIT, map);
    // Anything but the agent, a file of an earlier version included, means the API.
    config.source = if text(&map, "source").as_deref() == Some("agent") { Source::Agent } else { Source::Api };
    config.agent = text(&map, "agent").unwrap_or_default();
    // An entry that is not a name is left out, which gives that agent its default.
    if let Some(Value::Object(models)) = map.get("agent_models") {
      config.agent_models = models.keys().filter_map(|id| Some((id.clone(), text(models, id)?))).collect();
    }
    config.api_key = text(&map, "api_key").unwrap_or_default();
    config.api_key_saved = text(&map, "api_key_ref").is_some();
    config.api_url = text(&map, "api_url").unwrap_or_default();
    config.model = text(&map, "model").unwrap_or(config.model);
    config.language = text(&map, "language").unwrap_or(config.language);
    config.max_input_tokens =
      map.get("max_input_tokens").and_then(Value::as_u64).and_then(|value| u32::try_from(value).ok()).unwrap_or(config.max_input_tokens);
    config.deep_analysis = flag(&map, "deep_analysis", config.deep_analysis);
    config.one_line = flag(&map, "one_line", config.one_line);
    config.description = flag(&map, "description", config.description);
    config.why = flag(&map, "why", config.why);
    config.emoji = flag(&map, "emoji", config.emoji);
    config.omit_scope = flag(&map, "omit_scope", config.omit_scope);
    config.git_push = flag(&map, "git_push", config.git_push);
    config
  }

  /// Loads `commit.json`. The first time (no file yet), takes over the settings of an earlier setup's `~/.opencommit` file and saves them.
  /// A key found in either place moves into `store`.
  pub fn load_or_import(store: &dyn TokenStore) -> Self {
    let path = config_path();
    if path.exists() {
      return Self::load_migrated(&path, store);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    match Self::import_dotfile(&home.join(".opencommit")) {
      Some(mut config) => {
        // When the key cannot be stored the settings stay usable for this run and the dotfile still has the key, so the
        // next start imports it again.
        let _ = config.save(&path, store);
        config
      }
      None => Self::default(),
    }
  }

  /// Loads the file and moves a key that an earlier version kept in it as plain text into `store`, then rewrites the file
  /// without the key. If the key cannot be stored, the file is left alone and the key stays usable in memory, so it is never lost.
  pub fn load_migrated(path: &Path, store: &dyn TokenStore) -> Self {
    let mut config = Self::load(path);
    // A key in the loaded file can only be the legacy plain text one: a current file holds a reference.
    if !config.api_key.is_empty() {
      let _ = config.save(path, store);
    }
    config
  }

  /// Reads the settings an earlier setup kept in a `KEY=value` dotfile (the `~/.opencommit` file), so an API key already there is not lost.
  pub fn import_dotfile(path: &Path) -> Option<Self> {
    let contents = fs::read_to_string(path).ok()?;
    let mut config = Self::default();
    for line in contents.lines().map(str::trim).filter(|line| !line.starts_with('#')) {
      let Some((key, value)) = line.split_once('=') else { continue };
      let value = value.trim().trim_matches(|character| character == '"' || character == '\'');
      let empty = matches!(value, "" | "undefined" | "null");
      let flag = |current: bool| value.parse().unwrap_or(current);
      match key.trim() {
        "OCO_API_KEY" if !empty => config.api_key = value.into(),
        "OCO_API_URL" if !empty => config.api_url = value.into(),
        "OCO_MODEL" if !empty => config.model = value.into(),
        "OCO_LANGUAGE" if !empty => config.language = value.into(),
        "OCO_TOKENS_MAX_INPUT" => config.max_input_tokens = value.parse().unwrap_or(config.max_input_tokens),
        "OCO_ONE_LINE_COMMIT" => config.one_line = flag(config.one_line),
        "OCO_DESCRIPTION" => config.description = flag(config.description),
        "OCO_WHY" => config.why = flag(config.why),
        "OCO_EMOJI" => config.emoji = flag(config.emoji),
        "OCO_OMIT_SCOPE" => config.omit_scope = flag(config.omit_scope),
        "OCO_GITPUSH" => config.git_push = flag(config.git_push),
        _ => {}
      }
    }
    Some(config)
  }

  /// Writes the settings. The key goes to `store` and the file keeps only a reference to it; the file is private to the user
  /// from the moment it is created. The caller must have read the key first ([`Config::resolve_api_key`]): an empty `api_key`
  /// removes the saved one.
  ///
  /// If the key cannot be stored, nothing is written, so a file that still holds an older plain text key keeps it.
  pub fn save(&mut self, path: &Path, store: &dyn TokenStore) -> Result<(), String> {
    // The key is stored before the file is rewritten: a failure leaves the previous file, and the key it may hold, intact.
    if self.api_key.is_empty() {
      store.delete(API_KEY_REF);
      self.api_key_saved = false;
    } else {
      store.set(API_KEY_REF, &self.api_key)?;
      self.api_key_saved = true;
    }
    let value = json!({
      "source": match self.source {
        Source::Api => "api",
        Source::Agent => "agent",
      },
      "agent": self.agent,
      "agent_models": self.agent_models,
      "api_key_ref": self.api_key_saved.then_some(API_KEY_REF),
      "api_url": self.api_url,
      "model": self.model,
      "language": self.language,
      "max_input_tokens": self.max_input_tokens,
      "deep_analysis": self.deep_analysis,
      "one_line": self.one_line,
      "description": self.description,
      "why": self.why,
      "emoji": self.emoji,
      "omit_scope": self.omit_scope,
      "git_push": self.git_push,
    });
    if let Some(parent) = path.parent() {
      fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let value = ws_storage::stamped(path, &ws_storage::COMMIT, value);
    let bytes = serde_json::to_string_pretty(&value).map_err(|error| error.to_string())? + "\n";
    ws_storage::write_private(path, bytes.as_bytes()).map_err(|error| error.to_string())
  }
}
