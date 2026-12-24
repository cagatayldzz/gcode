//! The working tree's state: what changed, what waits to be synchronized and what is ignored.

use crate::*;
use git2::{Repository, Status, StatusOptions};
use std::path::{Path, PathBuf};

/// How a file differs from the last commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
  New,
  Modified,
  Deleted,
  Renamed,
  Conflicted,
}

impl ChangeKind {
  /// The one-letter mark shown beside the file.
  pub fn mark(self) -> &'static str {
    match self {
      Self::New => "A",
      Self::Modified => "M",
      Self::Deleted => "D",
      Self::Renamed => "R",
      Self::Conflicted => "!",
    }
  }
}

/// A changed file, with its path relative to the repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
  pub path: PathBuf,
  pub kind: ChangeKind,
  pub staged: bool,
  pub unstaged: bool,
  /// Where a renamed file was before, relative to the repository.
  pub from: Option<PathBuf>,
}

/// What the sidebar shows about a project's repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
  /// The checked-out branch, or a short commit id when HEAD is detached.
  pub branch: String,
  /// Files with changes in the working tree or the index, including untracked ones, sorted by path.
  pub changes: Vec<Change>,
  /// Where the branch stands against its remote; `None` when the repository has no remote.
  pub sync: Option<Sync>,
  pub operation: Operation,
  /// Why the changes could not be read (an unreadable index, for instance). While it is set, `changes` holds no information: an empty
  /// list means "unknown", never "clean". [`Summary::keep_last_known`] fills it with the last list that was read.
  pub status_error: Option<String>,
}

/// How the checked-out branch relates to its remote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sync {
  /// The remote the branch follows, or the first remote while the branch has no upstream yet (`origin` when there is one).
  pub remote: String,
  /// The remote's address.
  pub url: String,
  /// The branch has an upstream branch on the remote.
  pub upstream: bool,
  /// Commits only here, to push.
  pub ahead: usize,
  /// Commits only on the remote, to pull (as of the last fetch).
  pub behind: usize,
  /// When the remote was last fetched, from the time of `FETCH_HEAD`; `None` if never.
  pub last_fetched: Option<std::time::SystemTime>,
  /// The branch has at least one commit; a fresh repository has nothing to publish or push yet.
  pub has_commits: bool,
  /// Why `ahead` and `behind` could not be counted. While it is set they are not real zeros: they stand for "unknown" (or for the
  /// last known counts, when [`Summary::keep_last_known`] carried them over).
  pub counts_error: Option<String>,
  /// The branch has commits the remote's default branch does not, so there is something to open a pull request with.
  pub mergeable: bool,
}

/// Whether the checked-out branch has anything to bring into the remote's default branch: the one its `HEAD` points at, else
/// `main`, `master` or `develop`. When that cannot be told, the answer is yes, so that a pull request is never out of reach.
fn has_work_for_default(repository: &Repository, remote: &str, head: Option<&git2::Reference>) -> bool {
  let prefix = format!("refs/remotes/{remote}/");
  // A clone records the default branch in the remote's HEAD; a remote added by hand has none, hence the usual names.
  let pointed =
    repository.find_reference(&format!("{prefix}HEAD")).ok().and_then(|reference| reference.symbolic_target().ok().flatten().map(str::to_string));
  let base = pointed
    .into_iter()
    .chain(["main", "master", "develop"].map(|name| format!("{prefix}{name}")))
    .find_map(|reference| Some((repository.refname_to_id(&reference).ok()?, reference)));
  let (Some((base, reference)), Some(head)) = (base, head) else { return true };
  // The default branch never goes into itself, not even while it has commits that are not pushed yet.
  if head.shorthand().ok() == reference.strip_prefix(&prefix) {
    return false;
  }
  head.target().and_then(|local| repository.graph_ahead_behind(local, base).ok()).is_none_or(|(ahead, _)| ahead > 0)
}

/// Compare the current branch with its upstream to count commits ahead and behind.
pub(crate) fn sync_status(repository: &Repository) -> Option<Sync> {
  let remotes = repository.remotes().ok()?;
  let head = repository.head().ok().filter(|head| head.is_branch());
  let name = head.as_ref().and_then(|head| head.shorthand().ok()).map(str::to_string);
  let upstream =
    name.as_deref().and_then(|name| repository.find_branch(name, git2::BranchType::Local).ok()).and_then(|branch| branch.upstream().ok());
  let followed = head
    .as_ref()
    .and_then(|head| head.name().ok())
    .and_then(|name| repository.branch_upstream_remote(name).ok())
    .and_then(|remote| remote.as_str().ok().map(str::to_string));
  let remote = match followed {
    Some(remote) => remote,
    None => remotes.iter().flatten().find(|remote| *remote == "origin").or_else(|| remotes.iter().flatten().next())?.to_string(),
  };
  // A branch without an upstream has nothing to count; only a failed count is an error, and it must not look like "in sync".
  let (ahead, behind, counts_error) =
    match (head.as_ref().and_then(|head| head.target()), upstream.as_ref().and_then(|upstream| upstream.get().target())) {
      (Some(local), Some(remote)) => match repository.graph_ahead_behind(local, remote) {
        Ok((ahead, behind)) => (ahead, behind, None),
        Err(error) => (0, 0, Some(format!("Could not compare the branch with its remote: {}", error.message()))),
      },
      _ => (0, 0, None),
    };
  let last_fetched = std::fs::metadata(repository.path().join("FETCH_HEAD")).and_then(|meta| meta.modified()).ok();
  let url = repository.find_remote(&remote).ok().and_then(|found| found.url().ok().map(str::to_string)).unwrap_or_default();
  let has_commits = repository.head().ok().and_then(|head| head.target()).is_some();
  let mergeable = has_work_for_default(repository, &remote, head.as_ref());
  Some(Sync { remote, url, upstream: upstream.is_some(), ahead, behind, last_fetched, has_commits, counts_error, mergeable })
}

impl Summary {
  /// Count tracked and untracked changes for the project badge.
  pub fn changed(&self) -> usize {
    self.changes.len()
  }

  /// Whether the changed files and the commit counts were both read. Anything that acts on "nothing changed" or "nothing to push"
  /// must check this first.
  pub fn is_known(&self) -> bool {
    self.status_error.is_none() && self.sync.as_ref().is_none_or(|sync| sync.counts_error.is_none())
  }

  /// The first reason the state is not fully known, for a message to the user.
  pub fn problem(&self) -> Option<&str> {
    self.status_error.as_deref().or_else(|| self.sync.as_ref().and_then(|sync| sync.counts_error.as_deref()))
  }

  /// This summary with what a failed read could not provide taken from `previous`, the last one that was read for the same
  /// repository. The error stays set, so the interface can mark the values as stale instead of presenting them as current.
  pub fn keep_last_known(mut self, previous: Option<&Summary>) -> Self {
    let Some(previous) = previous else { return self };
    if self.status_error.is_some() {
      self.changes = previous.changes.clone();
    }
    if let (Some(sync), Some(last)) = (self.sync.as_mut(), previous.sync.as_ref()) {
      if sync.counts_error.is_some() && sync.remote == last.remote {
        (sync.ahead, sync.behind) = (last.ahead, last.behind);
      }
    }
    self
  }

  /// How many files have changes, and whether commits are waiting to be pushed (the branch is ahead of its remote, or was
  /// never published while the repository has a remote). Read [`Summary::is_known`] before trusting a zero.
  pub fn status(&self) -> (usize, bool) {
    let push = self.sync.as_ref().is_some_and(|sync| sync.has_commits && (sync.ahead > 0 || !sync.upstream));
    (self.changed(), push)
  }
}

/// Reads the repository containing `path`; `None` when it is not inside one.
/// The ignore rules (`.gitignore`, `.git/info/exclude`, global excludes) of the repository around a folder.
pub struct IgnoreRules {
  repository: Repository,
  root: PathBuf,
  /// Where `root` lies inside the working tree.
  base: PathBuf,
}

impl IgnoreRules {
  /// `None` outside a repository.
  pub fn open(root: &Path) -> Option<Self> {
    let repository = Repository::discover(root).ok()?;
    let base = root.canonicalize().ok()?.strip_prefix(repository.workdir()?.canonicalize().ok()?).ok()?.to_path_buf();
    Some(Self { repository, root: root.to_path_buf(), base })
  }

  /// Whether Git ignores `path`, which lies inside the folder given to `open`.
  pub fn is_ignored(&self, path: &Path) -> bool {
    path.strip_prefix(&self.root).is_ok_and(|relative| self.repository.is_path_ignored(self.base.join(relative)).unwrap_or(false))
  }
}

/// Collect the current branch, status counts, and sync state for a working project.
pub fn summary(path: &Path) -> Option<Summary> {
  let repository = Repository::discover(path).ok()?;
  let branch = match repository.head() {
    Ok(head) if head.is_branch() => head.shorthand().unwrap_or("HEAD").to_string(),
    Ok(head) => head.target().map(|id| id.to_string().chars().take(7).collect()).unwrap_or_else(|| "HEAD".into()),
    // A repository without commits still names its branch.
    Err(_) => repository
      .find_reference("HEAD")
      .ok()
      .and_then(|head| head.symbolic_target().ok().flatten().map(|name| name.trim_start_matches("refs/heads/").to_string()))?,
  };
  let mut options = StatusOptions::new();
  options.include_untracked(true).recurse_untracked_dirs(true).include_ignored(false).renames_head_to_index(true).renames_index_to_workdir(true);
  // A failed read is kept apart from an empty list, so the summary never reports a clean tree it did not see.
  let read = repository.statuses(Some(&mut options)).map(|statuses| {
    statuses
      .iter()
      .filter_map(|entry| {
        let status = entry.status();
        let kind = if status.contains(Status::CONFLICTED) {
          ChangeKind::Conflicted
        } else if status.intersects(Status::INDEX_NEW | Status::WT_NEW) {
          ChangeKind::New
        } else if status.intersects(Status::INDEX_DELETED | Status::WT_DELETED) {
          ChangeKind::Deleted
        } else if status.intersects(Status::INDEX_RENAMED | Status::WT_RENAMED) {
          ChangeKind::Renamed
        } else if status.is_empty() || status == Status::IGNORED {
          return None;
        } else {
          ChangeKind::Modified
        };
        // A renamed file's `entry.path()` is its old path: the new one is in the delta.
        let rename = (kind == ChangeKind::Renamed).then(|| entry.head_to_index().or_else(|| entry.index_to_workdir())).flatten();
        let path =
          rename.as_ref().and_then(|delta| delta.new_file().path()).map(Path::to_path_buf).or_else(|| entry.path().ok().map(PathBuf::from))?;
        let from = rename.as_ref().and_then(|delta| delta.old_file().path()).map(Path::to_path_buf);
        let staged =
          status.intersects(Status::INDEX_NEW | Status::INDEX_MODIFIED | Status::INDEX_DELETED | Status::INDEX_RENAMED | Status::INDEX_TYPECHANGE);
        let unstaged = status.intersects(Status::WT_NEW | Status::WT_MODIFIED | Status::WT_DELETED | Status::WT_RENAMED | Status::WT_TYPECHANGE);
        Some(Change { path, kind, from, staged, unstaged })
      })
      .collect::<Vec<Change>>()
  });
  let (mut changes, status_error) = match read {
    Ok(changes) => (changes, None),
    Err(error) => (Vec::new(), Some(format!("Could not read the working tree status: {}", error.message()))),
  };
  changes.sort_by(|a, b| a.path.cmp(&b.path));
  let sync = sync_status(&repository);
  Some(Summary { branch, changes, sync, operation: Operation::read(&repository), status_error })
}

/// The branch checked out in a folder; `None` outside a repository or while no branch is checked out.
pub fn checked_out_branch(path: &Path) -> Option<String> {
  let repository = Repository::discover(path).ok()?;
  let head = repository.find_reference("HEAD").ok()?;
  head.symbolic_target().ok().flatten()?.strip_prefix("refs/heads/").map(str::to_owned)
}

/// What the project menu shows beside a project: how many files have changes, and whether commits are waiting to be pushed
/// (the branch is ahead of its remote, or was never published while the repository has a remote). `None` outside a repository, and
/// when the state could not be read: no badge is better than a wrong "clean" one.
pub fn quick_status(path: &Path) -> Option<(usize, bool)> {
  let summary = summary(path)?;
  summary.is_known().then(|| summary.status())
}

/// Lines added and removed in each file that differs from the last commit, untracked files included. Binary files count as zero.
/// `root` may be a folder inside a repository; the paths are relative to the repository, as those of [`summary`] are.
pub fn line_counts(root: &Path) -> std::collections::HashMap<PathBuf, (usize, usize)> {
  let mut counts = std::collections::HashMap::new();
  let Ok(repository) = Repository::discover(root) else { return counts };
  // Before the first commit there is no tree: everything counts as added.
  let head = repository.head().ok().and_then(|head| head.peel_to_tree().ok());
  let mut options = git2::DiffOptions::new();
  options.include_untracked(true).recurse_untracked_dirs(true).show_untracked_content(true);
  let Ok(diff) = repository.diff_tree_to_workdir_with_index(head.as_ref(), Some(&mut options)) else { return counts };
  for index in 0..diff.deltas().len() {
    let Ok(Some(patch)) = git2::Patch::from_diff(&diff, index) else { continue };
    let Some(path) = patch.delta().new_file().path().map(Path::to_path_buf) else { continue };
    let Ok((_, added, removed)) = patch.line_stats() else { continue };
    counts.insert(path, (added, removed));
  }
  counts
}
