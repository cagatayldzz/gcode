//! Whether finished work is on the default branch of `origin`, read from what was last fetched or pushed.

use std::path::{Path, PathBuf};

use git2::{Oid, Repository};

/// Whether `commit` is `tip` or one of those before it.
fn holds(repository: &Repository, tip: Oid, commit: Oid) -> bool {
  tip == commit || repository.graph_descendant_of(tip, commit).unwrap_or(false)
}

/// The commit with which the work of `folder` is on `origin`'s default branch: `delivered` when it is there. Otherwise, unless the
/// work `needs_delivery` of that very commit, the tip of that branch, provided that nothing committed here waits to be pushed and
/// none of `files` (absolute) has changes left to commit.
pub fn pushed_work(folder: &Path, delivered: Option<&str>, files: &[PathBuf], needs_delivery: bool) -> Option<String> {
  let (_, tip) = crate::remote_default_tip(folder)?;
  let repository = Repository::discover(folder).ok()?;
  let tip_id = Oid::from_str(&tip).ok()?;
  if let Some(commit) = delivered.filter(|commit| Oid::from_str(commit).is_ok_and(|id| holds(&repository, tip_id, id))) {
    return Some(commit.to_string());
  }
  if needs_delivery {
    return None;
  }
  let head = repository.head().ok()?.peel_to_commit().ok()?.id();
  if !holds(&repository, tip_id, head) {
    return None;
  }
  // The folder of the repository is compared with resolved paths, since it may be reached through a link.
  let root = repository.workdir()?.canonicalize().ok()?;
  let waits = files.iter().any(|file| {
    let resolved = file.parent().and_then(|parent| parent.canonicalize().ok()).zip(file.file_name()).map(|(parent, name)| parent.join(name));
    let relative = resolved.as_deref().unwrap_or(file).strip_prefix(&root);
    // A file outside the repository, or one that is gone for good, has nothing to commit.
    relative.is_ok_and(|relative| repository.status_file(relative).is_ok_and(|status| !status.is_empty() && !status.is_ignored()))
  });
  (!waits).then_some(tip)
}
