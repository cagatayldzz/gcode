//! Taking secrets out of terminal output before it leaves the app: the values the app itself gave the shell, and what looks
//! like a token, a key or a password.

use crate::is_credential_name;

/// What stands in place of something removed.
const REDACTED: &str = "[redacted]";

/// How tokens of common services start.
const TOKEN_STARTS: [&str; 12] = ["ghp_", "gho_", "ghu_", "ghs_", "github_pat_", "glpat-", "sk-", "xoxb-", "xoxp-", "AKIA", "ASIA", "AIza"];

/// Returns `text` with every known value, token-like word, credential assignment, authorization header, URL password and
/// private key block replaced. It errs on the side of removing; it cannot promise to find every secret.
pub fn redact(text: &str, known: &[String]) -> String {
  let mut in_key = false;
  let mut lines = Vec::new();
  for line in text.lines() {
    if line.contains("-----BEGIN") && line.contains("PRIVATE KEY") {
      in_key = true;
      lines.push(REDACTED.to_owned());
    }
    if in_key {
      in_key = !(line.contains("-----END") && line.contains("PRIVATE KEY"));
      continue;
    }
    let mut line = line.to_owned();
    for value in known.iter().filter(|value| value.len() >= 4) {
      line = line.replace(value.as_str(), REDACTED);
    }
    lines.push(redact_words(&line));
  }
  let mut result = lines.join("\n");
  if text.ends_with('\n') {
    result.push('\n');
  }
  result
}

/// Replaces the secret-looking words of one line, keeping its spacing.
fn redact_words(line: &str) -> String {
  let mut result = String::with_capacity(line.len());
  // Set after `Bearer`, `Basic` or a lone credential flag: the next word is the secret.
  let mut secret_follows = false;
  for piece in line.split_inclusive(char::is_whitespace) {
    let word = piece.trim_end();
    let space = &piece[word.len()..];
    if word.is_empty() {
      result.push_str(space);
      continue;
    }
    let replaced = if secret_follows { Some(REDACTED.to_owned()) } else { redact_word(word) };
    secret_follows = matches!(word.trim_matches(['"', '\'']), "Bearer" | "Basic" | "--password" | "--token");
    result.push_str(replaced.as_deref().unwrap_or(word));
    result.push_str(space);
  }
  result
}

/// The replacement of one word, when it holds a secret.
fn redact_word(word: &str) -> Option<String> {
  let bare = word.trim_start_matches(['"', '\'']);
  if TOKEN_STARTS.iter().any(|start| bare.starts_with(start) && bare.len() >= start.len() + 8) {
    return Some(REDACTED.to_owned());
  }
  // `NAME=value` and `name: value` written together, for names that hold credentials.
  if let Some((name, value)) = word.split_once('=') {
    if !value.is_empty() && is_credential_name(name.trim_start_matches('-')) {
      return Some(format!("{name}={REDACTED}"));
    }
  }
  // `scheme://user:password@host`
  let (scheme, rest) = word.split_once("://")?;
  let (login, host) = rest.split_once('@')?;
  let (user, _) = login.split_once(':')?;
  (!login.contains('/')).then(|| format!("{scheme}://{user}:{REDACTED}@{host}"))
}
