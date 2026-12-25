//! Handles provider metadata, account persistence, credential storage, and token lookup.

use serde_json::{json, Value};
use std::{collections::HashMap, io, path::Path, sync::Mutex};
#[cfg(target_os = "macos")]
use std::{
  io::Write as _,
  process::{Command, Stdio},
};

/// A service that hosts Git repositories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
  GitHub,
  GitLab,
  AzureDevOps,
}

impl Provider {
  pub const ALL: [Provider; 3] = [Provider::GitHub, Provider::GitLab, Provider::AzureDevOps];

  /// Provide the stable provider identifier stored in configuration.
  pub fn id(self) -> &'static str {
    match self {
      Self::GitHub => "github",
      Self::GitLab => "gitlab",
      Self::AzureDevOps => "azure",
    }
  }

  /// Decode a provider identifier from persisted data or configuration.
  pub fn from_id(id: &str) -> Option<Self> {
    Self::ALL.into_iter().find(|provider| provider.id() == id)
  }

  /// Name the hosting provider in account and repository controls.
  pub fn label(self) -> &'static str {
    match self {
      Self::GitHub => "GitHub",
      Self::GitLab => "GitLab",
      Self::AzureDevOps => "Azure DevOps",
    }
  }

  /// The service's own address, used until the user names a self-hosted one.
  pub fn default_host(self) -> &'static str {
    match self {
      Self::GitHub => "github.com",
      Self::GitLab => "gitlab.com",
      Self::AzureDevOps => "dev.azure.com",
    }
  }

  /// How to create the token: where, what it must be allowed to do, and what else to watch for.
  pub fn token_guide(self) -> TokenGuide {
    match self {
      Self::GitHub => TokenGuide {
        place: "GitHub → Settings → Developer settings → Personal access tokens (fine-grained tokens are preferred).",
        permissions: &[
          ("Contents: Read and write", "clone, fetch, pull and push"),
          ("Pull requests: Read and write", "list and open pull requests"),
          ("Issues: Read and write", "list, publish, and manage issues with the Code Review extension"),
          ("Actions: Read and write", "read workflow runs and logs, rerun and cancel them"),
          ("Projects: Read-only", "optional: show GitHub Projects in the Code Review extension"),
          ("Metadata: Read-only", "added automatically"),
        ],
        note: "Choose the repositories the token may use (All repositories, or only the ones you work on). A classic token needs the `repo` scope instead, and `read:project` for Projects.",
      },
      Self::GitLab => TokenGuide {
        place: "GitLab → Preferences → Access tokens → Add new token.",
        permissions: &[("api", "list repositories, clone, push, and list and open merge requests")],
        note: "With only `read_repository` and `write_repository` Git works, but merge requests do not.",
      },
      Self::AzureDevOps => TokenGuide {
        place: "Azure DevOps → User settings → Personal access tokens → New Token.",
        permissions: &[
          ("Code: Read & write", "list repositories, clone, push, and list and open pull requests"),
          ("Work Items: Read & write", "optional: work items in the Code Review extension"),
        ],
        note: "Under Organization choose your organization, not \"All accessible organizations\": tokens for all organizations stop working on December 1, 2026. Pick Custom defined to see the Code scope.",
      },
    }
  }

  /// The permission pushing needs, as the service names it.
  pub fn push_permission(self) -> &'static str {
    match self {
      Self::GitHub => "Contents: Read and write (or the `repo` scope)",
      Self::GitLab => "the `write_repository` or `api` scope",
      Self::AzureDevOps => "Code: Read & write",
    }
  }

  /// The permission listing and opening pull requests needs, as the service names it.
  pub fn pull_request_permission(self) -> &'static str {
    match self {
      Self::GitHub => "Pull requests: Read and write (or the `repo` scope)",
      Self::GitLab => "the `api` scope",
      Self::AzureDevOps => "Code: Read & write",
    }
  }

  /// The permission creating and changing issues (work items on Azure DevOps) needs, as the service names it.
  pub fn issue_permission(self) -> &'static str {
    match self {
      Self::GitHub => "Issues: Read and write (or the `repo` scope)",
      Self::GitLab => "the `api` scope",
      Self::AzureDevOps => "Work Items: Read & write",
    }
  }

  /// The permission a refused request most likely lacks, for an error message.
  pub fn permission_hint(self) -> &'static str {
    match self {
      Self::GitHub => "Contents, Pull requests and Issues: Read and write, or the `repo` scope",
      Self::GitLab => "the `api` scope",
      Self::AzureDevOps => "Code: Read & write",
    }
  }
}

/// How to create an access token for a service.
#[derive(Clone, Copy, Debug)]
pub struct TokenGuide {
  /// Where in the service's settings tokens are created.
  pub place: &'static str,
  /// `(permission, what the app uses it for)`, named as the service names them.
  pub permissions: &'static [(&'static str, &'static str)],
  pub note: &'static str,
}

/// A connected account. The token is not part of it: see [`TokenStore`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
  pub provider: Provider,
  /// The host, such as `github.com` or `gitlab.example.com`. A full URL (`http://localhost:8080`) is used as it is.
  pub host: String,
  /// Azure DevOps only: the organization (`dev.azure.com/<organization>`).
  pub organization: Option<String>,
  /// Who the token belongs to, as the service reported when it was verified.
  pub username: String,
  /// What is wrong with the token's permissions, while something is: set when a push or a pull request is refused (or a check
  /// finds a permission missing), cleared when a check finds it fixed. A new token (connecting again) starts without one.
  pub issue: Option<String>,
}

impl Account {
  /// The address without a scheme: `github.com` for `https://github.com`.
  pub fn hostname(&self) -> &str {
    let host = self.host.trim().trim_end_matches('/');
    let host = host.split_once("://").map_or(host, |(_, rest)| rest);
    host.split('/').next().unwrap_or(host)
  }

  /// The address with a scheme, without a trailing slash.
  pub fn base_url(&self) -> String {
    let host = self.host.trim().trim_end_matches('/');
    if host.contains("://") {
      host.to_string()
    } else {
      format!("https://{host}")
    }
  }

  /// The page of the service where this account's tokens are listed and edited, to open in a browser. (GitHub does not tell the app
  /// which token is in use, so it is the list, not one token.)
  pub fn tokens_url(&self) -> String {
    let base = self.base_url();
    match self.provider {
      Provider::GitHub => format!("{base}/settings/personal-access-tokens"),
      Provider::GitLab => format!("{base}/-/user_settings/personal_access_tokens"),
      Provider::AzureDevOps => format!("{base}/{}/_usersSettings/tokens", self.organization.as_deref().unwrap_or_default()),
    }
  }

  /// What names this account in the token store and in lists.
  pub fn key(&self) -> String {
    match &self.organization {
      Some(organization) => format!("{}:{}:{}", self.provider.id(), self.hostname(), organization.to_lowercase()),
      None => format!("{}:{}:{}", self.provider.id(), self.hostname(), self.username.to_lowercase()),
    }
  }

  /// The name shown in lists: `octocat on github.com`, or `my-org on dev.azure.com`.
  pub fn label(&self) -> String {
    format!("{} on {}", self.organization.as_deref().unwrap_or(&self.username), self.hostname())
  }
}

/// Where tokens are kept. Only the account list goes to a file.
pub trait TokenStore: Send + Sync {
  fn get(&self, key: &str) -> Option<String>;
  fn set(&self, key: &str, token: &str) -> Result<(), String>;
  fn delete(&self, key: &str);
}

/// The system's credential store: the macOS Keychain (through the `security` program, as generic passwords of the product's service
/// name), the Windows Credential Manager, or the Secret Service on Linux (GNOME Keyring, KWallet). When the store is not available,
/// saving fails with the reason; nothing is ever written to a file instead.
///
/// A namespace (a profile's) prefixes every key, so the same account connected in two profiles has two tokens.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeychainStore {
  namespace: Option<String>,
}

const SERVICE: &str = ws_product::NAME;

/// The service name entries had under the product's previous name; they move to [`SERVICE`] the first time they are read.
#[cfg(target_os = "macos")]
const LEGACY_SERVICE: &str = ws_product::LEGACY_NAME;

/// One argument of a `security -i` command line: in double quotes, with the quotes and backslashes escaped. The password reaches the
/// program through its standard input, so it is never in a command line that other processes of the user could read.
#[cfg(target_os = "macos")]
fn quote(value: &str) -> String {
  format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

impl KeychainStore {
  /// A store whose entries belong to `namespace`; `None` is the unprefixed set that existed before namespaces.
  pub fn new(namespace: Option<String>) -> Self {
    Self { namespace }
  }

  /// Scope a credential key to this store's namespace.
  fn entry(&self, key: &str) -> String {
    match &self.namespace {
      Some(namespace) => format!("{namespace}:{key}"),
      None => key.to_string(),
    }
  }
}

/// The longest line `security -i` reads. A longer command is cut, and the rest is run (and quoted in the error) as another command.
#[cfg(target_os = "macos")]
const COMMAND_LIMIT: usize = 4096;

/// The password of a generic Keychain item, if there is one.
#[cfg(target_os = "macos")]
fn find_password(service: &str, account: &str) -> Option<String> {
  let output = Command::new("security").args(["find-generic-password", "-s", service, "-a", account, "-w"]).stderr(Stdio::null()).output().ok()?;
  output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim_end_matches('\n').to_string()).filter(|token| !token.is_empty())
}

/// Delete the matching service and account entry from the macOS Keychain.
#[cfg(target_os = "macos")]
fn delete_password(service: &str, account: &str) {
  let _ =
    Command::new("security").args(["delete-generic-password", "-s", service, "-a", account]).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

// The Keychain of macOS.
#[cfg(target_os = "macos")]
impl TokenStore for KeychainStore {
  /// Look up the account token through the macOS Keychain.
  fn get(&self, key: &str) -> Option<String> {
    let entry = self.entry(key);
    if let Some(token) = find_password(SERVICE, &entry) {
      return Some(token);
    }
    // A token saved under the previous service name moves to the current one, so nobody has to connect an account again.
    let token = find_password(LEGACY_SERVICE, &entry)?;
    if self.set(key, &token).is_ok() {
      delete_password(LEGACY_SERVICE, &entry);
    }
    Some(token)
  }

  /// Store the token under the profile's Keychain namespace.
  fn set(&self, key: &str, token: &str) -> Result<(), String> {
    if token.chars().any(char::is_control) {
      return Err("The token contains characters that cannot be stored.".into());
    }
    // The command goes through the standard input of `security -i`, never through its arguments, which other processes of
    // the user can read.
    let command = format!("add-generic-password -U -s {} -a {} -w {}\n", quote(SERVICE), quote(&self.entry(key)), quote(token));
    // Refused before it is sent, so no part of the value can come back in an error message.
    if command.len() >= COMMAND_LIMIT {
      return Err("The value is too long for one Keychain item.".into());
    }
    let mut child = Command::new("security")
      .arg("-i")
      .stdin(Stdio::piped())
      .stdout(Stdio::null())
      .stderr(Stdio::piped())
      .spawn()
      .map_err(|error| format!("Could not run the security program: {error}"))?;
    let written = child.stdin.take().map(|mut stdin| stdin.write_all(command.as_bytes()));
    let output = child.wait_with_output().map_err(|error| format!("Could not run the security program: {error}"))?;
    if output.status.success() && matches!(written, Some(Ok(()))) {
      Ok(())
    } else {
      Err(format!("Could not save the token in the Keychain: {}", String::from_utf8_lossy(&output.stderr).lines().next().unwrap_or("").trim()))
    }
  }

  /// Remove a token from this profile's Keychain entries.
  fn delete(&self, key: &str) {
    let entry = self.entry(key);
    delete_password(SERVICE, &entry);
    delete_password(LEGACY_SERVICE, &entry);
  }
}

/// Says why the credential store could not be used and what to do about it.
#[cfg(not(target_os = "macos"))]
fn unavailable(error: keyring::v1::Error) -> String {
  let hint = if cfg!(windows) { "" } else { " Start a Secret Service provider such as GNOME Keyring or KWallet and unlock it." };
  format!("The system's credential store did not save the token: {error}.{hint}")
}

// The Windows Credential Manager and the Secret Service of Linux.
#[cfg(not(target_os = "macos"))]
impl TokenStore for KeychainStore {
  /// Look up a token; a store that is not available has none.
  fn get(&self, key: &str) -> Option<String> {
    let bytes = keyring::v1::Entry::new(SERVICE, &self.entry(key)).ok()?.get_secret().ok()?;
    String::from_utf8(bytes).ok().filter(|token| !token.is_empty())
  }

  /// Store a token. Bytes and not text are stored: Windows would keep text as UTF-16 and halve the room of its small entries.
  fn set(&self, key: &str, token: &str) -> Result<(), String> {
    if token.chars().any(char::is_control) {
      return Err("The token contains characters that cannot be stored.".into());
    }
    keyring::v1::Entry::new(SERVICE, &self.entry(key)).and_then(|entry| entry.set_secret(token.as_bytes())).map_err(unavailable)
  }

  /// Remove a token from this profile's entries.
  fn delete(&self, key: &str) {
    if let Ok(entry) = keyring::v1::Entry::new(SERVICE, &self.entry(key)) {
      let _ = entry.delete_credential();
    }
  }
}

/// Tokens in memory, for tests and for runs that must not touch the Keychain.
#[derive(Default)]
pub struct MemoryStore(Mutex<HashMap<String, String>>);

impl TokenStore for MemoryStore {
  /// Read a test or in-memory credential without involving the system Keychain.
  fn get(&self, key: &str) -> Option<String> {
    self.0.lock().ok()?.get(key).cloned()
  }

  /// Replace the credential stored under the account key.
  fn set(&self, key: &str, token: &str) -> Result<(), String> {
    self.0.lock().map_err(|_| "The token store is unavailable.".to_string())?.insert(key.to_string(), token.to_string());
    Ok(())
  }

  /// Remove the credential from the in-memory store.
  fn delete(&self, key: &str) {
    if let Ok(mut tokens) = self.0.lock() {
      tokens.remove(key);
    }
  }
}

/// Gives `to` the token `from` holds under `key`, so that an account connected in one profile works in another without a new one.
pub fn copy_token(key: &str, from: &dyn TokenStore, to: &dyn TokenStore) -> Result<(), String> {
  let token = from.get(key).ok_or_else(|| "No token is stored for this account. Connect it again instead.".to_string())?;
  to.set(key, &token)
}

/// An account with its token: what a request to the service needs.
#[derive(Clone, PartialEq, Eq)]
pub struct Connection {
  pub account: Account,
  pub token: String,
}

impl std::fmt::Debug for Connection {
  /// Show connection metadata in diagnostics without exposing its token.
  fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    formatter.debug_struct("Connection").field("account", &self.account).field("token", &"…").finish()
  }
}

impl Connection {
  /// The user name and password Git over HTTPS takes for this account: the token is the password. GitHub and Azure DevOps
  /// accept any non-empty user name with a token, GitLab wants `oauth2`.
  pub fn git_login(&self) -> (String, String) {
    let username = match self.account.provider {
      Provider::GitLab => "oauth2".to_string(),
      _ if self.account.username.is_empty() => ws_product::slug(),
      _ => self.account.username.clone(),
    };
    (username, self.token.clone())
  }
}

/// The connected accounts (`accounts.json`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Accounts {
  pub items: Vec<Account>,
  /// The Keychain namespace of the profile these accounts belong to (see [`KeychainStore`]).
  pub namespace: Option<String>,
}

impl Accounts {
  /// The Keychain that holds these accounts' tokens.
  pub fn keychain(&self) -> KeychainStore {
    KeychainStore::new(self.namespace.clone())
  }

  /// Reads the list; a missing or damaged file gives an empty one.
  pub fn load(path: &Path) -> Self {
    Self::load_in(path, None)
  }

  /// Reads the list of the profile with this Keychain namespace.
  pub fn load_in(path: &Path, namespace: Option<String>) -> Self {
    let Some(root) = ws_storage::read_document(path, &ws_storage::ACCOUNTS) else {
      return Self { items: Vec::new(), namespace };
    };
    let items = root
      .get("accounts")
      .and_then(Value::as_array)
      .into_iter()
      .flatten()
      .filter_map(|item| {
        let text = |key: &str| item.get(key).and_then(Value::as_str).map(str::to_owned);
        Some(Account {
          provider: Provider::from_id(&text("provider")?)?,
          host: text("host")?,
          organization: text("organization").filter(|organization| !organization.is_empty()),
          username: text("username").unwrap_or_default(),
          issue: text("issue").filter(|issue| !issue.is_empty()),
        })
      })
      .collect();
    Self { items, namespace }
  }

  /// Store account metadata separately from the credentials held in the token store.
  pub fn save(&self, path: &Path) -> io::Result<()> {
    let value = json!({
      "accounts": self.items.iter().map(|account| json!({
        "provider": account.provider.id(),
        "host": account.host,
        "organization": account.organization,
        "username": account.username,
        "issue": account.issue,
      })).collect::<Vec<_>>(),
    });
    ws_storage::write_document(path, &ws_storage::ACCOUNTS, value)
  }

  /// Adds an account, or replaces the one with the same key (a new token for the same account).
  pub fn add(&mut self, account: Account) {
    match self.items.iter().position(|existing| existing.key() == account.key()) {
      Some(index) => self.items[index] = account,
      None => self.items.push(account),
    }
  }

  /// Removes an account and its token.
  pub fn remove(&mut self, key: &str, store: &dyn TokenStore) {
    self.items.retain(|account| account.key() != key);
    store.delete(key);
  }

  /// The account and token for the host of a remote URL (`https://github.com/a/b.git`, `git@gitlab.com:a/b.git`), with the
  /// repository it names. `None` when no connected account serves that host or the account has no token.
  pub fn for_remote(&self, url: &str, store: &dyn TokenStore) -> Option<(Connection, crate::RepoRef)> {
    self.items.iter().find_map(|account| {
      let repository = crate::RepoRef::for_account(account, url)?;
      let token = store.get(&account.key())?;
      Some((Connection { account: account.clone(), token }, repository))
    })
  }
}
