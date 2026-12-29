//! Reading the history of a repository: the commit list, the history of one file, one commit with its changes, and the cheap
//! stamp that tells whether any of it moved.

use crate::{patch_text, Change, ChangeKind, WHOLE_FILE};
use git2::{DiffOptions, Repository};
use std::{
  collections::{hash_map::DefaultHasher, HashMap, HashSet},
  hash::{Hash as _, Hasher as _},
  path::{Path, PathBuf},
  sync::{Arc, Mutex, PoisonError},
};

/// A commit in the history list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitInfo {
  /// The full id.
  pub id: String,
  /// The first seven characters of the id.
  pub short: String,
  /// The first line of the message.
  pub summary: String,
  /// The full ids of its parents, the first parent first.
  pub parents: Vec<String>,
  pub author: String,
  /// The people named in `Co-authored-by:` lines of the message, as `(name, email)`; the author is left out.
  pub co_authors: Vec<(String, String)>,
  /// When it was made, in seconds since 1970.
  pub time: i64,
  /// Not on the remote yet: the branch's upstream does not have it (or, without an upstream, no remote branch does).
  pub unpushed: bool,
  /// The tags that point at it.
  pub tags: Vec<String>,
}

/// A commit with what it changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitDetail {
  pub info: CommitInfo,
  /// The message after its first line.
  pub body: String,
  /// The author's e-mail address, empty when the commit has none.
  pub author_email: String,
  /// The files it changed, sorted by path (against its first parent; a first commit against nothing).
  pub files: Vec<Change>,
  pub additions: usize,
  pub deletions: usize,
}

/// The `Co-authored-by: Name <email>` lines of a message, each person once, without the author (matched by e-mail address).
fn co_authors(message: &str, author_email: &str) -> Vec<(String, String)> {
  let mut people: Vec<(String, String)> = Vec::new();
  for line in message.lines() {
    let Some((key, value)) = line.split_once(':') else { continue };
    if !key.trim().eq_ignore_ascii_case("co-authored-by") {
      continue;
    }
    let value = value.trim();
    let (name, email) = match value.rsplit_once('<') {
      Some((name, rest)) => (name.trim(), rest.trim_end().trim_end_matches('>').trim()),
      None => (value, ""),
    };
    let same = |other: &(String, String)| if email.is_empty() { other.0 == name } else { other.1.eq_ignore_ascii_case(email) };
    let is_author = !email.is_empty() && email.eq_ignore_ascii_case(author_email);
    if name.is_empty() || is_author || people.iter().any(same) {
      continue;
    }
    people.push((name.to_string(), email.to_string()));
  }
  people
}

/// Build the history row with author, time, tags, and unpublished status.
pub(crate) fn commit_info(
  commit: &git2::Commit,
  unpushed: &std::collections::HashSet<git2::Oid>,
  tags: &std::collections::HashMap<git2::Oid, Vec<String>>,
) -> CommitInfo {
  let id = commit.id().to_string();
  CommitInfo {
    short: id.chars().take(7).collect(),
    id,
    parents: commit.parent_ids().map(|parent| parent.to_string()).collect(),
    summary: commit.summary().ok().flatten().unwrap_or("").to_string(),
    author: commit.author().name().unwrap_or("").to_string(),
    co_authors: co_authors(commit.message().unwrap_or(""), commit.author().email().unwrap_or("")),
    time: commit.time().seconds(),
    unpushed: unpushed.contains(&commit.id()),
    tags: tags.get(&commit.id()).cloned().unwrap_or_default(),
  }
}

/// What marks the rows of a history. Finding it walks everything the remote does not have and reads every tag, however few rows are
/// asked for.
struct Labels {
  unpushed: HashSet<git2::Oid>,
  tags: HashMap<git2::Oid, Vec<String>>,
}

/// The labels of one worktree, with the state of the references they were read from.
struct KeptLabels {
  repository: PathBuf,
  state: String,
  labels: Arc<Labels>,
}

/// How many worktrees keep their labels, so that the memory stays bounded however many are opened.
const KEPT_LABELS: usize = 8;

/// The labels read last, the most recently used at the end.
static LABELS: Mutex<Vec<KeptLabels>> = Mutex::new(Vec::new());

/// The labels of this repository. Every further page of a history asks for them again, so they are walked anew only when something
/// they depend on has moved.
fn labels(repository: &Repository) -> Result<Arc<Labels>, String> {
  let remotes = repository.remotes().map(|remotes| !remotes.is_empty()).unwrap_or(false);
  // Read before the walk: a reference that moves during it changes the stamp, so the next read walks again. A remote that was just
  // added has no references yet, so it is part of the state by itself.
  let state = reference_stamp(repository).map(|stamp| format!("{remotes}:{stamp}"));
  let path = repository.path();
  if let Some(state) = &state {
    let mut kept = LABELS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(index) = kept.iter().position(|kept| kept.repository == path && kept.state == *state) {
      let found = kept.remove(index);
      let labels = found.labels.clone();
      kept.push(found);
      return Ok(labels);
    }
  }
  // Walked without the lock, so that a large repository does not hold up the others.
  let labels = Arc::new(read_labels(repository, remotes)?);
  if let Some(state) = state {
    let mut kept = LABELS.lock().unwrap_or_else(PoisonError::into_inner);
    kept.retain(|kept| kept.repository != path);
    if kept.len() >= KEPT_LABELS {
      kept.remove(0);
    }
    kept.push(KeptLabels { repository: path.to_path_buf(), state, labels: labels.clone() });
  }
  Ok(labels)
}

/// Walks the commits the remote does not have and reads which commit each tag points at.
fn read_labels(repository: &Repository, remotes: bool) -> Result<Labels, String> {
  // Commits the remote does not have: from HEAD without what the upstream (else every remote branch) reaches.
  let mut unpushed = HashSet::new();
  if remotes {
    let mut walk = repository.revwalk().map_err(|error| error.message().to_string())?;
    walk.push_head().map_err(|error| error.message().to_string())?;
    let upstream = repository
      .head()
      .ok()
      .and_then(|head| head.shorthand().ok().map(str::to_string))
      .and_then(|name| repository.find_branch(&name, git2::BranchType::Local).ok())
      .and_then(|branch| branch.upstream().ok())
      .and_then(|upstream| upstream.get().target());
    match upstream {
      Some(target) => {
        let _ = walk.hide(target);
      }
      None => {
        let _ = walk.hide_glob("refs/remotes/*");
      }
    }
    unpushed.extend(walk.filter_map(Result::ok));
  }
  let mut tags: HashMap<git2::Oid, Vec<String>> = HashMap::new();
  let _ = repository.tag_foreach(|id, name| {
    if let Some(commit) = repository.find_object(id, None).ok().and_then(|object| object.peel_to_commit().ok()) {
      tags.entry(commit.id()).or_default().push(String::from_utf8_lossy(name).trim_start_matches("refs/tags/").to_string());
    }
    true
  });
  Ok(Labels { unpushed, tags })
}

/// The last `limit` commits reachable from HEAD, newest first, with which of them are not on the remote yet and their tags.
pub fn history(path: &Path, limit: usize) -> Result<Vec<CommitInfo>, String> {
  let repository = Repository::discover(path).map_err(|error| error.message().to_string())?;
  // Only a branch without commits has an empty history; any other failure (a ref locked by a running fetch, say) is reported, so
  // that it is not shown as "no commits" and can be tried again.
  if let Err(error) = repository.head() {
    return match error.code() {
      git2::ErrorCode::UnbornBranch | git2::ErrorCode::NotFound => Ok(Vec::new()),
      _ => Err(error.message().to_string()),
    };
  }
  let labels = labels(&repository)?;
  let mut walk = repository.revwalk().map_err(|error| error.message().to_string())?;
  walk.set_sorting(git2::Sort::TIME).map_err(|error| error.message().to_string())?;
  walk.push_head().map_err(|error| error.message().to_string())?;
  Ok(
    walk
      .filter_map(Result::ok)
      .filter_map(|id| repository.find_commit(id).ok())
      .take(limit)
      .map(|commit| commit_info(&commit, &labels.unpushed, &labels.tags))
      .collect(),
  )
}

/// Returns the most recent commits that changed the selected path, starting at HEAD.
pub fn file_history(path: &Path, limit: usize) -> Result<Vec<CommitInfo>, String> {
  let result = |error: git2::Error| error.message().to_owned();
  let repository = Repository::discover(path.parent().ok_or("The file has no parent folder.")?).map_err(result)?;
  let workdir = repository.workdir().ok_or("The repository has no working tree.")?;
  let parent = path.parent().ok_or("The file has no parent folder.")?;
  let parent = parent.canonicalize().map_err(|error| error.to_string())?;
  let relative = parent.strip_prefix(workdir).map_err(|_| "The file is outside the Git working tree.")?;
  let relative = relative.join(path.file_name().ok_or("The file has no name.")?);
  match repository.head() {
    Ok(_) => {}
    Err(error) if matches!(error.code(), git2::ErrorCode::UnbornBranch | git2::ErrorCode::NotFound) => return Ok(Vec::new()),
    Err(error) => return Err(result(error)),
  }

  let mut walk = repository.revwalk().map_err(result)?;
  walk.set_sorting(git2::Sort::TIME).map_err(result)?;
  walk.push_head().map_err(result)?;
  let entry = |commit: &git2::Commit| -> Result<Option<(git2::Oid, i32)>, String> {
    let tree = commit.tree().map_err(result)?;
    Ok(tree.get_path(&relative).ok().map(|entry| (entry.id(), entry.filemode())))
  };
  let mut history = Vec::new();
  for id in walk {
    if history.len() == limit {
      break;
    }
    let commit = repository.find_commit(id.map_err(result)?).map_err(result)?;
    let previous = match commit.parent(0) {
      Ok(parent) => entry(&parent)?,
      Err(_) => None,
    };
    if entry(&commit)? != previous {
      history.push(commit_info(&commit, &Default::default(), &Default::default()));
    }
  }
  Ok(history)
}

/// Compare the commit with its first parent or the empty tree for an initial commit.
fn commit_diff<'a>(repository: &'a Repository, commit: &git2::Commit, file: Option<&Path>) -> Result<git2::Diff<'a>, String> {
  let tree = commit.tree().map_err(|error| error.message().to_string())?;
  let parent = commit.parent(0).ok().and_then(|parent| parent.tree().ok());
  let mut options = DiffOptions::new();
  if let Some(file) = file {
    // `pathspec` can fail in libgit2 0.22 (a path with a NUL byte); such a file then shows no diff.
    if options.pathspec(file).is_ok() {
      options.context_lines(WHOLE_FILE);
    }
  }
  repository.diff_tree_to_tree(parent.as_ref(), Some(&tree), Some(&mut options)).map_err(|error| error.message().to_string())
}

/// What a commit says and changed.
pub fn commit_detail(path: &Path, id: &str) -> Result<CommitDetail, String> {
  let repository = Repository::discover(path).map_err(|error| error.message().to_string())?;
  let commit =
    repository.find_commit(git2::Oid::from_str(id).map_err(|error| error.message().to_string())?).map_err(|error| error.message().to_string())?;
  let diff = commit_diff(&repository, &commit, None)?;
  let mut files: Vec<Change> = diff
    .deltas()
    .filter_map(|delta| {
      let kind = match delta.status() {
        git2::Delta::Added | git2::Delta::Untracked => ChangeKind::New,
        git2::Delta::Deleted => ChangeKind::Deleted,
        git2::Delta::Renamed => ChangeKind::Renamed,
        git2::Delta::Conflicted => ChangeKind::Conflicted,
        _ => ChangeKind::Modified,
      };
      let file = if kind == ChangeKind::Deleted { delta.old_file().path() } else { delta.new_file().path() }?;
      Some(Change { path: file.to_path_buf(), kind, from: None, staged: false, unstaged: false })
    })
    .collect();
  files.sort_by(|a, b| a.path.cmp(&b.path));
  let stats = diff.stats().map_err(|error| error.message().to_string())?;
  let message = commit.message().unwrap_or("");
  let body = message.split_once('\n').map(|(_, rest)| rest.trim().to_string()).unwrap_or_default();
  let author = commit.author();
  let author_email = author.email().unwrap_or_default().to_string();
  Ok(CommitDetail {
    info: commit_info(&commit, &std::collections::HashSet::new(), &std::collections::HashMap::new()),
    body,
    author_email,
    files,
    additions: stats.insertions(),
    deletions: stats.deletions(),
  })
}

/// The unified diff of one file in a commit, against its first parent, with the whole file as context. `file` is relative to the repository.
pub fn commit_file_diff(path: &Path, id: &str, file: &Path) -> Result<String, String> {
  let repository = Repository::discover(path).map_err(|error| error.message().to_string())?;
  let commit =
    repository.find_commit(git2::Oid::from_str(id).map_err(|error| error.message().to_string())?).map_err(|error| error.message().to_string())?;
  let diff = commit_diff(&repository, &commit, Some(file))?;
  patch_text(&diff)
}

/// A cheap stamp of what History draws: the checked-out branch and its upstream, and every local branch, remote branch and tag,
/// without walking commits or peeling tag objects.
pub fn history_stamp(path: &Path) -> Option<String> {
  let repository = Repository::discover(path).ok()?;
  reference_stamp(&repository)
}

/// The stamp of [`history_stamp`] for a repository that is already open.
fn reference_stamp(repository: &Repository) -> Option<String> {
  let head = repository.head().ok();
  let current = head.as_ref().and_then(|head| head.name().ok().map(str::to_string)).unwrap_or_default();
  let target = head.as_ref().and_then(|head| head.target()).map(|id| id.to_string()).unwrap_or_default();
  let upstream = repository.branch_upstream_name(&current).ok().and_then(|name| name.as_str().ok().map(str::to_string)).unwrap_or_default();
  // Another branch can move, appear or go while the checked-out one stays. Sort by ref name so storage order is irrelevant.
  let mut references = Vec::new();
  for reference in repository.references().ok()?.filter_map(Result::ok) {
    let name = reference.name_bytes();
    if [&b"refs/heads/"[..], b"refs/remotes/", b"refs/tags/"].iter().any(|prefix| name.starts_with(prefix)) {
      // A symbolic reference such as `origin/HEAD` has no target of its own.
      references.push((name.to_vec(), reference.target()));
    }
  }
  references.sort_unstable();
  let mut hash = DefaultHasher::new();
  references.hash(&mut hash);
  Some(format!("{current}:{target}:{upstream}:{:016x}", hash.finish()))
}
