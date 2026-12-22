//! Whose sign-in an agent account is: the person's name from the files the agent keeps, and the masked form shown on screen.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// What stands in for the hidden letters. Its length is fixed, so that it does not tell how long the word is.
const HIDDEN: &str = "***";

/// The file an agent describes its sign-in in; `folder` is that of an added account, `None` the agent's own sign-in.
pub(crate) fn sign_in_file(agent: &str, folder: Option<PathBuf>) -> Option<PathBuf> {
  let chosen = |variable: &str| folder.clone().or_else(|| std::env::var_os(variable).map(PathBuf::from));
  match agent {
    // Without a folder of its own, Claude Code keeps this file in the home folder and not in `.claude`.
    "claude" => Some(chosen("CLAUDE_CONFIG_DIR").or_else(std::env::home_dir)?.join(".claude.json")),
    "codex" => Some(chosen("CODEX_HOME").or_else(|| Some(std::env::home_dir()?.join(".codex")))?.join("auth.json")),
    _ => None,
  }
}

/// The full name of the person signed in, read from the agent's own file; `None` when the file does not say. Reads the disk, so
/// call it off the interface thread.
pub(crate) fn read_name(agent: &str, file: &Path) -> Option<String> {
  let kept: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
  let name = match agent {
    "claude" => {
      let account = kept.get("oauthAccount")?;
      // An older sign-in has only the name the person is called by.
      ["fullName", "displayName"].iter().find_map(|field| account.get(field)?.as_str().filter(|name| !name.trim().is_empty()))?.to_owned()
    }
    "codex" => {
      // The name is in the middle part of the identity token. It is only shown, never trusted, so the signature is not checked.
      let claims = kept.get("tokens")?.get("id_token")?.as_str()?.split('.').nth(1)?;
      let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims.trim_end_matches('=')).ok()?).ok()?;
      claims.get("name")?.as_str()?.to_owned()
    }
    _ => return None,
  };
  Some(name).filter(|name| !name.trim().is_empty())
}

/// Hides all but the first two letters of each word: `Ada Lovelace` becomes `Ad*** Lo***`. At least one letter of a longer word
/// stays hidden.
pub(crate) fn masked(name: &str) -> String {
  let mask = |word: &str| {
    let shown = word.chars().count().saturating_sub(1).clamp(1, 2);
    word.chars().take(shown).chain(HIDDEN.chars()).collect::<String>()
  };
  name.split_whitespace().map(mask).collect::<Vec<_>>().join(" ")
}

/// The label of an account whose person is not known: an email is masked without its host, any other label is not personal.
pub(crate) fn masked_label(label: &str) -> String {
  label.split_once('@').map_or_else(|| label.to_owned(), |(user, _)| masked(user))
}

/// Numbers the labels that repeat, since two sign-ins of one person would otherwise look the same.
pub(crate) fn told_apart(labels: Vec<String>) -> Vec<String> {
  labels
    .iter()
    .enumerate()
    .map(|(at, label)| match labels[..at].iter().filter(|earlier| *earlier == label).count() {
      0 => label.clone(),
      earlier => format!("{label} ({})", earlier + 1),
    })
    .collect()
}
