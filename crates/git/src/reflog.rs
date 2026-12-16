//! The reflog of HEAD: where it has been, to find commits that no branch reaches any more.

use git2::Repository;
use std::path::Path;

/// How many reflog entries are read.
pub const REFLOG_LIMIT: usize = 200;

/// One movement of HEAD, newest first.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReflogEntry {
  /// The commit HEAD moved to.
  pub id: String,
  /// What moved it, as Git recorded it: `commit: …`, `reset: moving to …`.
  pub message: String,
  /// When, in seconds since 1970.
  pub time: i64,
  /// The commits of this state that HEAD no longer reaches: what a branch made here would bring back.
  pub lost: usize,
}

/// Reads the newest entries of HEAD's reflog. Nothing is changed; recovering is creating a branch at an entry's commit.
pub fn reflog(path: &Path) -> Result<Vec<ReflogEntry>, String> {
  let message = |error: git2::Error| error.message().to_owned();
  let repository = Repository::discover(path).map_err(message)?;
  let head = repository.head().ok().and_then(|head| head.target());
  let log = repository.reflog("HEAD").map_err(message)?;
  Ok(
    log
      .iter()
      .take(REFLOG_LIMIT)
      .map(|entry| {
        let id = entry.id_new();
        let lost = head.and_then(|head| repository.graph_ahead_behind(id, head).ok()).map_or(0, |(ahead, _)| ahead);
        ReflogEntry {
          id: id.to_string(),
          message: entry.message().ok().flatten().unwrap_or_default().to_owned(),
          time: entry.committer().when().seconds(),
          lost,
        }
      })
      .collect(),
  )
}

/// The commits a branch made at `id` would bring back: those reachable from it that HEAD does not reach, newest first. It
/// previews a recovery without changing anything.
pub fn lost_commits(path: &Path, id: &str, limit: usize) -> Result<Vec<crate::CommitInfo>, String> {
  let message = |error: git2::Error| error.message().to_owned();
  let repository = Repository::discover(path).map_err(message)?;
  let commit = repository.find_commit(git2::Oid::from_str(id).map_err(message)?).map_err(message)?;
  let mut walk = repository.revwalk().map_err(message)?;
  walk.set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::TIME).map_err(message)?;
  walk.push(commit.id()).map_err(message)?;
  if let Some(head) = repository.head().ok().and_then(|head| head.target()) {
    walk.hide(head).map_err(message)?;
  }
  let (unpushed, tags) = Default::default();
  Ok(
    walk
      .filter_map(Result::ok)
      .filter_map(|id| repository.find_commit(id).ok())
      .take(limit)
      .map(|commit| crate::history::commit_info(&commit, &unpushed, &tags))
      .collect(),
  )
}
