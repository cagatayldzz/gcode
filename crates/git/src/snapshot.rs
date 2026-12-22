//! What a working folder holds at one moment, so that the files a command changed can be told by comparing two moments.

use git2::Repository;
use std::{
  collections::BTreeMap,
  path::{Path, PathBuf},
  time::SystemTime,
};

/// The time and size of a file; `None` for one that is gone.
type Stamp = Option<(Option<SystemTime>, u64)>;

/// The uncommitted files of a repository and the commit they stand on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
  root: PathBuf,
  head: Option<git2::Oid>,
  /// Relative to the root.
  files: BTreeMap<PathBuf, Stamp>,
}

/// Looks at the repository that holds `path`; `None` outside one and when its state could not be read.
pub fn snapshot(path: &Path) -> Option<Snapshot> {
  let summary = crate::summary(path)?;
  if !summary.is_known() {
    return None;
  }
  let repository = Repository::discover(path).ok()?;
  let root = repository.workdir()?.to_path_buf();
  let head = repository.head().ok().and_then(|head| head.target());
  // A file that was changed before can change again, which only its time and size tell.
  let stamp = |file: &Path| root.join(file).symlink_metadata().ok().map(|data| (data.modified().ok(), data.len()));
  let files = summary.changes.into_iter().map(|change| (change.path.clone(), stamp(&change.path))).collect();
  Some(Snapshot { root, head, files })
}

/// The files (absolute) that differ between two moments, those committed in between included.
pub fn changed_between(before: &Snapshot, after: &Snapshot) -> Vec<PathBuf> {
  if before.root != after.root {
    return Vec::new();
  }
  let committed = committed_between(before, after);
  // Another commit without new work on top, such as a switched branch, says nothing about who changed the files.
  if before.head != after.head && committed.is_empty() {
    return Vec::new();
  }
  let mut files: Vec<PathBuf> =
    after.files.iter().filter(|(file, stamp)| before.files.get(*file) != Some(*stamp)).map(|(file, _)| file.clone()).collect();
  // A file that is as committed again was changed back, unless the commit took it in as it was.
  files.extend(before.files.keys().filter(|file| before.head == after.head && !after.files.contains_key(*file)).cloned());
  files.extend(committed);
  files.sort();
  files.dedup();
  files.into_iter().map(|file| before.root.join(file)).collect()
}

/// The files of the commits made on top of the earlier moment; none when the later commit does not build on it.
fn committed_between(before: &Snapshot, after: &Snapshot) -> Vec<PathBuf> {
  let (Some(old), Some(new)) = (before.head, after.head) else { return Vec::new() };
  if old == new {
    return Vec::new();
  }
  let read = || -> Result<Vec<PathBuf>, git2::Error> {
    let repository = Repository::open(&before.root)?;
    if !repository.graph_descendant_of(new, old)? {
      return Ok(Vec::new());
    }
    let (old, new) = (repository.find_commit(old)?.tree()?, repository.find_commit(new)?.tree()?);
    let diff = repository.diff_tree_to_tree(Some(&old), Some(&new), None)?;
    Ok(diff.deltas().filter_map(|delta| delta.new_file().path().or(delta.old_file().path()).map(Path::to_owned)).collect())
  };
  read().unwrap_or_default()
}
