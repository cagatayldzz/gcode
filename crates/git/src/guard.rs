//! Which repositories may run their own programs, and how every other one is kept from it.
//!
//! A folder brings its `.git/config` and hooks with it, and Git runs what they name: a file system monitor, a filter, an SSH command,
//! a credential helper, a hook. In a project the user has not trusted, every `git` this crate starts is told to use the user's own
//! value (or nothing) for each such setting. Reading through libgit2 runs none of them and needs no guard.

use git2::Repository;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{LazyLock, RwLock};

/// The trusted folders, listed per owner (a profile), so that one profile's change never drops another's.
static TRUSTED: LazyLock<RwLock<HashMap<String, Vec<PathBuf>>>> = LazyLock::new(Default::default);

/// Replaces the folders `owner` trusts. Nothing is trusted until this is called.
pub fn set_trusted_projects(owner: &str, roots: Vec<PathBuf>) {
  let roots = roots.iter().map(|root| canonical(root)).collect();
  // A panic elsewhere leaves the map whole, so a poisoned lock is still read and written.
  TRUSTED.write().unwrap_or_else(std::sync::PoisonError::into_inner).insert(owner.to_owned(), roots);
}

// One spelling for one folder, whichever link led to it.
fn canonical(path: &Path) -> PathBuf {
  path.canonicalize().unwrap_or_else(|_| path.to_owned())
}

// The working folder of the repository that holds `path`.
fn workdir(path: &Path) -> Option<PathBuf> {
  Repository::discover(path).ok()?.workdir().map(canonical)
}

/// Whether the repository at `path` may run its own programs and receive a stored login: a trusted folder belongs to it. A folder
/// outside any repository (where a clone starts) has no configuration or hooks of its own to distrust.
pub(crate) fn is_trusted(path: &Path) -> bool {
  if Repository::discover(path).is_err() {
    return true;
  }
  let (folder, repository) = (canonical(path), workdir(path));
  let trusted = TRUSTED.read().unwrap_or_else(std::sync::PoisonError::into_inner);
  trusted.values().flatten().any(|root| *root == folder || (repository.is_some() && workdir(root) == repository))
}

/// The `git` command for the repository at `path`, with the login shell's `PATH`. In an untrusted repository it carries the settings
/// that stop the repository from running programs. Git hands them on to the `git` processes it starts itself.
pub(crate) fn git_command(path: &Path) -> Result<Command, String> {
  let mut command = Command::new("git");
  crate::shell_path::apply(&mut command);
  // Git runs often and in the background; on Windows each run would otherwise open a console window.
  ws_process::hide_console(&mut command);
  command.arg("-C").arg(path);
  if is_trusted(path) {
    return Ok(command);
  }
  // Settings go through the environment, not `-c`: a filter or driver name may hold `=`, which `-c` cannot express. Settings the
  // app itself was started with stay, and these come after them.
  let inherited: usize = std::env::var("GIT_CONFIG_COUNT").ok().and_then(|count| count.parse().ok()).unwrap_or(0);
  let settings = overrides(&read_config(path)?);
  for (index, (key, value)) in settings.iter().enumerate() {
    command.env(format!("GIT_CONFIG_KEY_{}", inherited + index), key);
    command.env(format!("GIT_CONFIG_VALUE_{}", inherited + index), value);
  }
  command.env("GIT_CONFIG_COUNT", (inherited + settings.len()).to_string());
  Ok(command)
}

/// One configured value and whether it comes from the repository itself.
struct Entry {
  local: bool,
  key: String,
  value: String,
}

// Lists the configuration in effect, included files too. Listing runs nothing. A configuration that cannot be read stops the command.
fn read_config(path: &Path) -> Result<Vec<Entry>, String> {
  let mut command = Command::new("git");
  crate::shell_path::apply(&mut command);
  // Git runs often and in the background; on Windows each run would otherwise open a console window.
  ws_process::hide_console(&mut command);
  let output = command
    .arg("-C")
    .arg(path)
    .args(["config", "--list", "--show-scope", "--includes", "-z"])
    .output()
    .map_err(|error| format!("Could not run git: {error}"))?;
  if !output.status.success() {
    return Err(format!("Git could not read this repository's configuration: {}", String::from_utf8_lossy(&output.stderr).trim()));
  }
  let text = String::from_utf8_lossy(&output.stdout);
  let mut fields = text.split('\0');
  let mut entries = Vec::new();
  // Each entry is its scope, then the key and, after a line break, the value. A key without a value means `true`.
  while let (Some(scope), Some(pair)) = (fields.next(), fields.next()) {
    let (key, value) = pair.split_once('\n').unwrap_or((pair, "true"));
    entries.push(Entry { local: matches!(scope, "local" | "worktree"), key: key.to_owned(), value: value.to_owned() });
  }
  Ok(entries)
}

// The settings that replace what an untrusted repository configured, in the order Git must read them.
fn overrides(entries: &[Entry]) -> Vec<(String, String)> {
  // What the user configured outside this repository; the last value of a key is the one in effect.
  let own = |key: &str| entries.iter().rev().find(|entry| !entry.local && entry.key == key).map(|entry| entry.value.clone());
  let mut settings = BTreeMap::new();
  let mut set = |key: &str, fallback: &str| {
    settings.insert(key.to_owned(), own(key).unwrap_or_else(|| fallback.to_owned()));
  };
  // Set whatever the repository says: hooks live in its folder without any setting, and submodules carry configurations of their own.
  set("core.fsmonitor", "false");
  set("core.hooksPath", "/dev/null");
  set("protocol.ext.allow", "never");
  set("submodule.recurse", "false");
  set("fetch.recurseSubmodules", "false");
  set("push.recurseSubmodules", "no");
  set("diff.ignoreSubmodules", "dirty");
  let mut helpers = Vec::new();
  for entry in entries.iter().filter(|entry| entry.local) {
    let key = entry.key.as_str();
    // Git prints the section and the variable in lower case, and the name between them as written.
    let Some((section, rest)) = key.split_once('.') else { continue };
    let (name, variable) = rest.rsplit_once('.').map_or((None, rest), |(name, variable)| (Some(name), variable));
    match (section, name, variable) {
      ("core", None, "sshcommand") => set(key, "ssh"),
      ("core", None, "askpass" | "gitproxy" | "alternaterefscommand" | "editor" | "pager") => set(key, ""),
      ("sequence", None, "editor") | ("pager", None, _) | ("diff", None, "external") => set(key, ""),
      ("gpg", None, "program") | ("gpg", Some("openpgp"), "program") => set(key, "gpg"),
      ("gpg", Some("ssh"), "program") => set(key, "ssh-keygen"),
      ("gpg", Some("x509"), "program") => set(key, "gpgsm"),
      ("gpg", Some("ssh"), "defaultkeycommand") => set(key, ""),
      ("filter", Some(name), "clean" | "smudge" | "process") => {
        set(key, "");
        // A required filter that does nothing would fail the command.
        set(&format!("filter.{name}.required"), "false");
      }
      ("diff", Some(_), "command" | "textconv") | ("trailer", Some(_), "command" | "cmd") => set(key, ""),
      ("merge", Some(_), "driver") => set(key, "false"),
      ("lfs", Some(name), "path" | "clean" | "smudge") if name.starts_with("customtransfer.") || name.starts_with("extension.") => set(key, ""),
      ("gc", None, "recentobjectshook") => set(key, ""),
      // Hooks written into the configuration are not stopped by `core.hooksPath`.
      ("hook", Some(name), "command") => {
        set(key, "");
        set(&format!("hook.{name}.enabled"), "false");
      }
      ("submodule", Some(_), "update") if entry.value.starts_with('!') => set(key, "checkout"),
      ("http", _, "sslverify") => set(key, "true"),
      ("http", _, "proxy") | ("remote", Some(_), "proxy") => set(key, ""),
      ("credential", _, "helper") if !helpers.contains(&key) => helpers.push(key),
      _ => {}
    }
  }
  let mut settings: Vec<(String, String)> = settings.into_iter().collect();
  // Helpers add up: an empty value drops every one configured so far, and the user's own are then added back.
  if !helpers.is_empty() {
    settings.push(("credential.helper".into(), String::new()));
    let own_helpers = entries.iter().filter(|entry| !entry.local && entry.key.starts_with("credential.") && entry.key.ends_with(".helper"));
    settings.extend(own_helpers.map(|entry| (entry.key.clone(), entry.value.clone())));
  }
  settings
}
