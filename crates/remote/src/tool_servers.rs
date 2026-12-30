//! The tool servers of a project as a paired phone manages them, on the files and approvals the desktop already uses.
//!
//! A definition can hold credentials and folders of this computer, so none is ever sent as written: each word is shown only when
//! it is of a kind that cannot be either, and everything else is masked. What is masked cannot be reviewed on a phone, so such a
//! server can be switched off or removed from there, but not switched on or changed. A change names the revision of the list it
//! was made from, and a server a phone adds or changes is off until it is switched on in a second, reviewed step.

use ring::{hmac, rand::SystemRandom};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::{
  path::{Path, PathBuf},
  sync::OnceLock,
};
use ws_storage::{tool_servers_in, ToolServer, Trust, PROJECT_TOOL_FILE};

/// The most servers told to a phone.
const LISTED: usize = 100;

/// The most arguments a server a phone writes may have.
const ARGUMENTS: usize = 32;

/// The longest word of a definition that is shown, or taken from a phone.
const WORD: usize = 200;

/// What stands for a part that stays on the computer.
const MASK: &str = "•••";

/// Programs that run whatever text they are given, which a phone may not name.
const SHELLS: [&str; 12] = ["sh", "bash", "zsh", "fish", "dash", "ksh", "csh", "tcsh", "cmd", "powershell", "pwsh", "env"];

/// Parts of an option's name after which the next word is taken for a credential.
const SECRET_OPTIONS: [&str; 8] = ["token", "key", "secret", "pass", "auth", "cred", "header", "cookie"];

/// Words that are not names of packages and are still safe to show.
const PLAIN_WORDS: [&str; 7] = ["run", "exec", "dlx", "stdio", "serve", "start", "latest"];

/// Where the servers of one project are written.
pub struct ToolPlace<'a> {
  /// The profile's `tool_servers.json`.
  pub profile_file: &'a Path,
  /// The folder of the listed project.
  pub project: &'a Path,
  /// The folder approvals of the project are recorded under.
  pub key: &'a Path,
  /// Whether the user trusts the project.
  pub trusted: bool,
}

/// The file a server is defined in, as a phone names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolSource {
  /// The profile's own file, offered to every project.
  Profile,
  /// The project's `.mcp.json`.
  Project,
}

/// A server as a phone writes it. There is no field for a credential, an environment variable or a header.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ToolDraft {
  /// A server reached at an address.
  Http { url: String },
  /// A program started with arguments; no shell reads them.
  Command {
    command: String,
    #[serde(default)]
    args: Vec<String>,
  },
}

/// One change a phone asks for.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum ToolChange {
  /// A new server, switched off.
  Add { source: ToolSource, name: String, draft: ToolDraft },
  /// A new definition for a listed server, which switches it off.
  Edit { server: String, draft: ToolDraft },
  /// Removes a listed server from its file.
  Remove { server: String },
  /// Allows the listed definition to start for the project.
  Enable { server: String },
  /// Takes that back.
  Disable { server: String },
}

/// Why a change is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolRefusal {
  /// The project is not trusted.
  Untrusted,
  /// The list changed since the phone read it.
  Stale,
  /// The server is no longer listed.
  Gone,
  /// Part of the definition cannot be shown, so it is decided on the computer.
  Hidden,
  /// The file is one a phone does not write.
  ReadOnly,
  /// The file already has a server of that name.
  Exists,
  /// The name is not one a server may have.
  Name,
  /// The address or command is not one a phone may write.
  Draft,
}

/// What a change does, worked out before anything is written. The approvals are changed first, so that a failure halfway leaves
/// a server off rather than on.
#[derive(Debug)]
pub struct ToolPlan {
  /// The file to write, the name in it and its new definition; `None` removes it.
  pub write: Option<(PathBuf, String, Option<Value>)>,
  /// The server to allow or to take back: its name, its exact definition and which of both.
  approve: Option<(String, String, bool)>,
  /// Definitions whose approvals are dropped, so that a written server never starts off allowed.
  forget: Vec<(String, String)>,
  /// Whether they are dropped for every project, as for a server of the profile.
  everywhere: bool,
  key: PathBuf,
}

// Applying the approvals of a plan.
impl ToolPlan {
  /// Changes the approvals; the file of [`ToolPlan::write`] is written after they are saved.
  pub fn apply(&self, trust: &mut Trust) {
    for (name, signature) in &self.forget {
      let key = &self.key;
      let everywhere = self.everywhere;
      trust.tools.retain(|(project, known, allowed)| !((everywhere || project == key) && known == name && allowed == signature));
    }
    if let Some((name, signature, approved)) = &self.approve {
      trust.set_tool_approved(&self.key, name, signature, *approved);
    }
  }

  /// Whether the approvals change at all.
  pub fn changes_trust(&self) -> bool {
    self.approve.is_some() || !self.forget.is_empty()
  }
}

/// One server of a file.
struct Entry {
  server: ToolServer,
  file: PathBuf,
  source: ToolSource,
  /// Whether a phone may write its file.
  writable: bool,
}

/// The key of this run, so that ids and revisions cannot be used to guess what a definition holds.
fn run_key() -> &'static hmac::Key {
  static KEY: OnceLock<hmac::Key> = OnceLock::new();
  // A computer without random numbers cannot serve phones at all; a fixed key then only loses that protection.
  KEY.get_or_init(|| hmac::Key::generate(hmac::HMAC_SHA256, &SystemRandom::new()).unwrap_or_else(|_| hmac::Key::new(hmac::HMAC_SHA256, &[0; 32])))
}

/// A short keyed digest of the parts, each set apart so that they cannot run into each other.
fn digest(parts: &[&str]) -> String {
  let mut context = hmac::Context::with_key(run_key());
  for part in parts {
    context.update(&(part.len() as u64).to_le_bytes());
    context.update(part.as_bytes());
  }
  context.sign().as_ref().iter().take(16).map(|byte| format!("{byte:02x}")).collect()
}

/// Whether a file is a link or lies elsewhere than it says, which a phone does not write through.
fn is_link(file: &Path) -> bool {
  file.symlink_metadata().is_ok_and(|metadata| metadata.file_type().is_symlink())
}

/// Every server the project's assistants would find, in the order the desktop lists them.
fn entries(place: &ToolPlace) -> Vec<Entry> {
  let mut found: Vec<Entry> = Vec::new();
  let own = place.project.join(PROJECT_TOOL_FILE);
  for directory in place.project.ancestors() {
    let file = directory.join(PROJECT_TOOL_FILE);
    // Only the project's own file is written; those above it belong to more than this project.
    let writable = file == own && !is_link(&file);
    for server in tool_servers_in(&file) {
      if !found.iter().any(|entry| entry.server == server) {
        found.push(Entry { server, file: file.clone(), source: ToolSource::Project, writable });
      }
    }
  }
  for server in tool_servers_in(place.profile_file) {
    found.push(Entry { server, file: place.profile_file.to_path_buf(), source: ToolSource::Profile, writable: true });
  }
  found
}

/// The id a phone names a listed server by.
fn id(entry: &Entry) -> String {
  digest(&["server", &entry.file.to_string_lossy(), &entry.server.name, &entry.server.signature()])
}

/// The revision of everything a change is judged by.
fn revision(place: &ToolPlace, entries: &[Entry], trust: &Trust) -> String {
  let mut parts = vec![place.key.to_string_lossy().into_owned(), place.trusted.to_string()];
  for entry in entries {
    parts.push(id(entry));
    parts.push(trust.tool_approved(place.key, &entry.server.name, &entry.server.signature()).to_string());
  }
  digest(&parts.iter().map(String::as_str).collect::<Vec<_>>())
}

/// A word made of letters, or of few digits: what names are made of and tokens are not.
fn is_name_part(part: &str) -> bool {
  let digits = part.chars().filter(char::is_ascii_digit).count();
  part.len() <= 24 && part.chars().all(|character| character.is_ascii_alphanumeric()) && (digits <= 2 || (digits == part.len() && digits <= 6))
}

/// Whether every part of a text between `-`, `_` and `.` is a name.
fn is_name(text: &str) -> bool {
  !text.is_empty() && text.len() <= WORD && text.split(['-', '_', '.']).all(is_name_part)
}

/// Whether an argument names a package or an image of a tool server, with a version or not.
fn is_package(word: &str) -> bool {
  let (name, version) = match word.char_indices().skip(1).find(|(_, character)| matches!(character, '@' | ':')) {
    Some((at, _)) => (&word[..at], Some(&word[at + 1..])),
    None => (word, None),
  };
  let scoped = name.strip_prefix('@');
  let parts: Vec<&str> = scoped.unwrap_or(name).split('/').collect();
  let shaped = parts.len() <= 2 && parts.iter().all(|part| is_name(part));
  // A bare word could be a password; a package says what it is by its scope or by naming the protocol.
  shaped && (scoped.is_some() || name.contains("mcp")) && version.is_none_or(is_name)
}

/// Whether a text is only a reference to a variable, which the assistant fills in on the computer.
fn is_reference(text: &str) -> bool {
  let name = text.strip_prefix("${").and_then(|rest| rest.strip_suffix('}'));
  name.is_some_and(|name| !name.is_empty() && name.chars().all(|character| character.is_ascii_alphanumeric() || character == '_'))
}

/// Whether an argument is an option without a value written into it.
fn is_option(word: &str) -> bool {
  match (word.strip_prefix("--"), word.strip_prefix('-')) {
    (Some(long), _) => long.len() <= 30 && is_name(long),
    // A longer short option may carry its value, as in `-pPASSWORD`.
    (None, Some(short)) => (1..=2).contains(&short.len()) && short.chars().all(|character| character.is_ascii_alphabetic()),
    _ => false,
  }
}

/// Whether the word after this one is taken for a credential.
fn asks_for_secret(word: &str) -> bool {
  let lower = word.to_ascii_lowercase();
  matches!(word, "-p" | "-k" | "-H" | "-t") || (word.starts_with('-') && SECRET_OPTIONS.iter().any(|part| lower.contains(part)))
}

/// The arguments as a phone sees them, and whether all of them are shown.
fn shown_arguments(arguments: &[&str]) -> (Vec<String>, bool) {
  let mut whole = true;
  let mut secret = false;
  let shown = arguments
    .iter()
    .map(|word| {
      let safe = is_reference(word)
        || (!secret && (is_option(word) || is_package(word) || PLAIN_WORDS.contains(word) || (word.len() <= 6 && is_digits(word))));
      secret = asks_for_secret(word);
      whole &= safe;
      if safe { *word } else { MASK }.to_string()
    })
    .collect();
  (shown, whole)
}

/// Whether a text is a number.
fn is_digits(text: &str) -> bool {
  !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// The address as a phone sees it, and whether it is all of it. Logins, queries and parts of a path that could be tokens are
/// masked.
fn shown_url(url: &str) -> (String, bool) {
  let Some((scheme, rest)) = url.split_once("://").filter(|(scheme, _)| matches!(*scheme, "http" | "https")) else {
    return (MASK.to_string(), false);
  };
  let cut = rest.find(['?', '#']);
  let (rest, mut whole) = (&rest[..cut.unwrap_or(rest.len())], cut.is_none());
  let (authority, path) = rest.split_once('/').map_or((rest, None), |(authority, path)| (authority, Some(path)));
  let host = match authority.rsplit_once('@') {
    Some((_, host)) => {
      whole = false;
      host
    }
    None => authority,
  };
  let plain = |character: char| character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | ':' | '[' | ']');
  if host.is_empty() || host.len() > WORD || !host.chars().all(plain) {
    return (MASK.to_string(), false);
  }
  let mut shown = format!("{scheme}://{host}");
  if let Some(path) = path {
    for part in path.split('/') {
      let safe = part.is_empty() || (part.len() <= 24 && is_name(part));
      whole &= safe;
      shown.push('/');
      shown.push_str(if safe { part } else { MASK });
    }
  }
  if cut.is_some() {
    shown.push('?');
    shown.push_str(MASK);
  }
  (shown, whole)
}

/// What a definition holds, as far as a phone is told.
struct Shown {
  kind: &'static str,
  url: Option<String>,
  command: Option<String>,
  args: Vec<String>,
  /// The environment variables and headers: each name, with its value only when that is a reference.
  settings: Vec<String>,
  /// Whether nothing is masked or left out.
  whole: bool,
}

/// Reads a definition for showing. A key this does not know counts as something left out.
fn shown(definition: &Value) -> Shown {
  let mut told = Shown { kind: "other", url: None, command: None, args: Vec::new(), settings: Vec::new(), whole: true };
  let Some(fields) = definition.as_object() else {
    told.whole = false;
    return told;
  };
  for (key, value) in fields {
    match (key.as_str(), value) {
      ("type", Value::String(kind)) => told.whole &= matches!(kind.as_str(), "http" | "sse" | "stdio"),
      ("url", Value::String(url)) => {
        let (url, whole) = shown_url(url);
        told.url = Some(url);
        told.whole &= whole;
      }
      ("command", Value::String(command)) => {
        let base = command.rsplit(['/', '\\']).next().unwrap_or_default();
        let safe = !base.is_empty() && is_name(base);
        let name = if safe { base } else { MASK };
        // A folder of this computer is not told, so a program named by its path is only shown by its name.
        let bare = safe && base == command;
        told.command = Some(if base == command { name.to_string() } else { format!("{MASK}/{name}") });
        told.whole &= bare;
      }
      ("args", Value::Array(arguments)) => {
        let words: Vec<&str> = arguments.iter().filter_map(Value::as_str).collect();
        let (args, whole) = shown_arguments(&words);
        told.args = args;
        told.whole &= whole && words.len() == arguments.len();
      }
      ("env" | "headers", Value::Object(entries)) => {
        for (name, value) in entries {
          let named = is_setting_name(name);
          let reference = value.as_str().filter(|value| is_reference(value));
          told.whole &= named && reference.is_some();
          let name = if named { name.as_str() } else { MASK };
          told.settings.push(format!("{name} = {}", reference.unwrap_or(MASK)));
        }
      }
      _ => told.whole = false,
    }
  }
  match (&told.command, &told.url) {
    (Some(_), None) => told.kind = "command",
    (None, Some(_)) => told.kind = "http",
    // Both or neither: which one an assistant takes is not ours to guess.
    _ => told.whole = false,
  }
  told
}

/// Whether the name of a variable or header is one, rather than something put in its place.
fn is_setting_name(name: &str) -> bool {
  !name.is_empty() && name.len() <= 64 && name.chars().all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
}

/// How a server stands without starting or contacting it: whether its program is installed.
fn health(definition: &Value) -> &'static str {
  match definition.get("command").and_then(Value::as_str) {
    Some(command) if Path::new(command).is_absolute() => ["missing", "found"][usize::from(Path::new(command).is_file())],
    // A relative path depends on the folder the assistant starts in.
    Some(command) if !command.contains(['/', '\\']) => ["missing", "found"][usize::from(ws_language::find_program(command).is_some())],
    _ => "unchecked",
  }
}

/// The servers of a project as a phone is told them, with the revision a change has to name.
pub fn list_tool_servers(place: &ToolPlace, trust: &Trust) -> Value {
  let entries = entries(place);
  let servers: Vec<Value> = entries
    .iter()
    .take(LISTED)
    .map(|entry| {
      let definition = &entry.server.definition;
      let told = shown(definition);
      let name = if is_setting_name(&entry.server.name) { entry.server.name.as_str() } else { MASK };
      let enabled = place.trusted && trust.tool_approved(place.key, &entry.server.name, &entry.server.signature());
      let source = match entry.source {
        ToolSource::Profile => "profile",
        ToolSource::Project => "project",
      };
      json!({ "id": id(entry), "name": name, "source": source, "kind": told.kind, "url": told.url, "command": told.command,
        "args": told.args, "settings": told.settings, "hidden": !told.whole, "writable": entry.writable, "enabled": enabled,
        "health": health(definition) })
    })
    .collect();
  json!({ "trusted": place.trusted, "revision": revision(place, &entries, trust), "servers": servers,
    "more": entries.len().saturating_sub(LISTED) })
}

/// The definition a phone's draft stands for. Only what can be shown back in full is taken, so that nothing a phone writes can
/// hide from the review that switches it on.
fn definition(draft: &ToolDraft) -> Result<Value, ToolRefusal> {
  let definition = match draft {
    ToolDraft::Http { url } => {
      let url = url.trim();
      let local = ["http://localhost", "http://127.0.0.1"]
        .iter()
        .any(|start| url.strip_prefix(start).is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/'])));
      // Without encryption only a server on this computer is reached.
      if url.len() > WORD || !(url.starts_with("https://") || local) || url.chars().any(|character| character.is_whitespace()) {
        return Err(ToolRefusal::Draft);
      }
      json!({ "type": "http", "url": url })
    }
    ToolDraft::Command { command, args } => {
      let program = command.trim();
      let stem = program.to_ascii_lowercase();
      let stem = stem.strip_suffix(".exe").unwrap_or(&stem);
      if SHELLS.contains(&stem) || args.len() > ARGUMENTS || args.iter().any(|word| word.len() > WORD) {
        return Err(ToolRefusal::Draft);
      }
      let mut definition = Map::from_iter([("command".to_string(), program.into())]);
      definition.insert("args".into(), args.clone().into());
      Value::Object(definition)
    }
  };
  match shown(&definition).whole {
    true => Ok(definition),
    false => Err(ToolRefusal::Draft),
  }
}

/// Works out what a change does, against the list as it is now. `seen` is the revision the phone was shown.
pub fn plan_tool_change(place: &ToolPlace, trust: &Trust, seen: &str, change: &ToolChange) -> Result<ToolPlan, ToolRefusal> {
  if !place.trusted {
    return Err(ToolRefusal::Untrusted);
  }
  let entries = entries(place);
  if revision(place, &entries, trust) != seen {
    return Err(ToolRefusal::Stale);
  }
  let listed = |server: &str| entries.iter().find(|entry| id(entry) == server).ok_or(ToolRefusal::Gone);
  let mut plan = ToolPlan { write: None, approve: None, forget: Vec::new(), everywhere: false, key: place.key.to_path_buf() };
  match change {
    ToolChange::Add { source, name, draft } => {
      if !is_setting_name(name) {
        return Err(ToolRefusal::Name);
      }
      let file = match source {
        ToolSource::Profile => place.profile_file.to_path_buf(),
        ToolSource::Project => place.project.join(PROJECT_TOOL_FILE),
      };
      if *source == ToolSource::Project && is_link(&file) {
        return Err(ToolRefusal::ReadOnly);
      }
      if tool_servers_in(&file).iter().any(|server| server.name == *name) {
        return Err(ToolRefusal::Exists);
      }
      let definition = definition(draft)?;
      // An approval left over from an earlier server of this name would switch the new one on.
      plan.forget.push((name.clone(), ToolServer { name: name.clone(), definition: definition.clone() }.signature()));
      plan.everywhere = *source == ToolSource::Profile;
      plan.write = Some((file, name.clone(), Some(definition)));
    }
    ToolChange::Edit { server, draft } => {
      let entry = listed(server)?;
      if !entry.writable {
        return Err(ToolRefusal::ReadOnly);
      }
      // What the phone was not shown would be lost, or carried to an address or program it chose.
      if !shown(&entry.server.definition).whole {
        return Err(ToolRefusal::Hidden);
      }
      let mut definition = definition(draft)?;
      // An address keeps being read as the kind of stream it was, which a phone's draft does not name.
      if definition.get("url").is_some() && entry.server.definition.get("type").and_then(Value::as_str) == Some("sse") {
        definition["type"] = "sse".into();
      }
      let name = entry.server.name.clone();
      let changed = ToolServer { name: name.clone(), definition: definition.clone() };
      plan.forget = vec![(name.clone(), entry.server.signature()), (name.clone(), changed.signature())];
      plan.everywhere = entry.source == ToolSource::Profile;
      plan.write = Some((entry.file.clone(), name, Some(definition)));
    }
    ToolChange::Remove { server } => {
      let entry = listed(server)?;
      if !entry.writable {
        return Err(ToolRefusal::ReadOnly);
      }
      plan.forget.push((entry.server.name.clone(), entry.server.signature()));
      plan.everywhere = entry.source == ToolSource::Profile;
      plan.write = Some((entry.file.clone(), entry.server.name.clone(), None));
    }
    ToolChange::Enable { server } => {
      let entry = listed(server)?;
      if !shown(&entry.server.definition).whole || !is_setting_name(&entry.server.name) {
        return Err(ToolRefusal::Hidden);
      }
      plan.approve = Some((entry.server.name.clone(), entry.server.signature(), true));
    }
    ToolChange::Disable { server } => {
      let entry = listed(server)?;
      plan.approve = Some((entry.server.name.clone(), entry.server.signature(), false));
    }
  }
  Ok(plan)
}
