//! Searching history: commits whose message mentions a text, or whose changes added or removed it.

use std::{
  path::Path,
  process::{Command, Stdio},
};

/// The most commits a search returns, so a common word does not build a huge list.
pub const SEARCH_LIMIT: usize = 100;

/// What a search looks at.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SearchKind {
  /// The commit message (case-insensitive).
  Message,
  /// Changes that added or removed the text (Git's pickaxe, `-S`), which finds when a line of code appeared or went away.
  Content,
}

/// One commit found.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FoundCommit {
  pub id: String,
  pub summary: String,
  pub author: String,
  pub time: i64,
}

/// Searches the history of every branch for `query`, newest first. The text is matched literally, never as a pattern or an option.
pub fn search_commits(path: &Path, query: &str, kind: SearchKind) -> Result<Vec<FoundCommit>, String> {
  let query = query.trim();
  if query.is_empty() {
    return Err("Write what to look for.".into());
  }
  if query.contains('\0') {
    return Err("The text cannot contain a null character.".into());
  }
  let limit = format!("--max-count={SEARCH_LIMIT}");
  let mut arguments = vec!["log", "--all", "--no-color", &limit, "--format=%H%x1f%an%x1f%ct%x1f%s", "--fixed-strings"];
  let pattern = match kind {
    SearchKind::Message => {
      arguments.push("--regexp-ignore-case");
      format!("--grep={query}")
    }
    SearchKind::Content => format!("-S{query}"),
  };
  arguments.push(&pattern);
  // Nothing after this marker can be read as an option, whatever the query holds.
  arguments.push("--");
  let output = Command::new("git")
    .arg("-C")
    .arg(path)
    .args(&arguments)
    .env("GIT_TERMINAL_PROMPT", "0")
    .stdin(Stdio::null())
    .output()
    .map_err(|error| format!("Could not run git: {error}"))?;
  if !output.status.success() {
    return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
  }
  Ok(
    String::from_utf8_lossy(&output.stdout)
      .lines()
      .filter_map(|line| {
        let mut parts = line.split('\u{1f}');
        Some(FoundCommit {
          id: parts.next()?.to_owned(),
          author: parts.next()?.to_owned(),
          time: parts.next()?.parse().ok()?,
          summary: parts.next().unwrap_or_default().to_owned(),
        })
      })
      .collect(),
  )
}
