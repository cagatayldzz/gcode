//! Small reads of a repository: its last commit, authors, line history and where repositories are.

use git2::Repository;
use std::path::{Path, PathBuf};

/// Creates the folder `parent/name` (it must not exist yet) and starts a repository on `main` in it.
pub fn create_project(parent: &Path, name: &str) -> Result<std::path::PathBuf, String> {
  let name = name.trim();
  if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
    return Err("Enter a project name without slashes.".into());
  }
  let path = parent.join(name);
  if path.exists() {
    return Err(format!("{} already exists.", path.display()));
  }
  std::fs::create_dir_all(&path).map_err(|error| format!("Could not create {}: {error}", path.display()))?;
  // libgit2 0.22 checks the branch name while the option is set, so a refused name is reported here.
  let mut options = git2::RepositoryInitOptions::new();
  options.initial_head("main").map_err(|error| error.message().to_string())?;
  Repository::init_opts(&path, &options).map_err(|error| error.message().to_string())?;
  Ok(path)
}

/// The first line of the last commit's message.
pub fn head_summary(path: &Path) -> Option<String> {
  let repository = Repository::discover(path).ok()?;
  let commit = repository.head().ok()?.peel_to_commit().ok()?;
  commit.summary().ok().flatten().map(str::to_string)
}

/// The full id of the commit HEAD is on; `None` outside a repository or before the first commit.
pub fn head_id(path: &Path) -> Option<String> {
  let repository = Repository::discover(path).ok()?;
  let commit = repository.head().ok()?.peel_to_commit().ok()?;
  Some(commit.id().to_string())
}

/// People who made recent commits, as `(name, email)`, the person committing excluded: the suggestions for a co-author. Scans at
/// most `scan` commits and returns at most `limit` people, most recent first.
pub fn recent_authors(path: &Path, scan: usize, limit: usize) -> Vec<(String, String)> {
  let Ok(repository) = Repository::discover(path) else { return Vec::new() };
  let me = repository.signature().ok().and_then(|signature| signature.email().ok().map(str::to_lowercase));
  let Ok(mut walk) = repository.revwalk() else { return Vec::new() };
  if walk.push_head().is_err() {
    return Vec::new();
  }
  let mut seen = std::collections::HashSet::new();
  let mut found = Vec::new();
  for id in walk.filter_map(Result::ok).take(scan) {
    let Ok(commit) = repository.find_commit(id) else { continue };
    let author = commit.author();
    let (Ok(name), Ok(email)) = (author.name(), author.email()) else { continue };
    let key = email.to_lowercase();
    if name.is_empty() || email.is_empty() || Some(&key) == me.as_ref() || !seen.insert(key) {
      continue;
    }
    found.push((name.to_string(), email.to_string()));
    if found.len() >= limit {
      break;
    }
  }
  found
}

/// The summary and the description of the last commit, to fill the commit box when amending.
pub fn head_message(path: &Path) -> Option<(String, String)> {
  let repository = Repository::discover(path).ok()?;
  let commit = repository.head().ok()?.peel_to_commit().ok()?;
  let message = commit.message().ok()?;
  let (summary, rest) = message.split_once('\n').unwrap_or((message, ""));
  Some((summary.trim().to_string(), rest.trim().to_string()))
}

/// The folders directly inside `folder` that are Git repositories, sorted by name. Folders that cannot be read are skipped.
pub fn find_repositories(folder: &Path) -> Vec<PathBuf> {
  let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
  let mut found: Vec<PathBuf> = entries.filter_map(Result::ok).map(|entry| entry.path()).filter(|path| path.join(".git").exists()).collect();
  found.sort_by_key(|path| path.file_name().map(|name| name.to_string_lossy().to_lowercase()));
  found
}

/// Commit attribution for a line in the editor's current buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineBlame {
  pub author: String,
  /// When the commit was made, in seconds since 1970.
  pub time: i64,
  pub commit: String,
  pub summary: String,
}

/// Attribute a one-based line to its commit, accounting for insertions and edits in the unsaved buffer.
pub fn blame_line(path: &Path, line: usize, buffer: &[u8]) -> Option<LineBlame> {
  let repository = Repository::discover(path.parent()?).ok()?;
  let workdir = repository.workdir()?.canonicalize().ok()?;
  let absolute = path.canonicalize().ok()?;
  let relative = absolute.strip_prefix(workdir).ok()?;
  let committed = repository.blame_file(relative, None).ok()?;
  let current = committed.blame_buffer(buffer).ok()?;
  let hunk = current.get_line(line)?;
  let id = hunk.final_commit_id();
  // libgit2 attributes uncommitted changes to the zero object ID.
  let commit = repository.find_commit(id).ok()?;
  let signature = commit.author();
  Some(LineBlame {
    author: signature.name().unwrap_or("Unknown author").to_owned(),
    time: commit.time().seconds(),
    commit: id.to_string(),
    summary: commit.summary().ok().flatten().unwrap_or_default().to_owned(),
  })
}
