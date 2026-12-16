//! What a permanent link to lines of a file needs: the commit, the file's path in the repository, and what to warn about when
//! the link would not show the same lines.

use git2::{BranchType, Repository};
use std::path::Path;

/// Where a link to a file points.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermalinkSource {
  /// The full id of HEAD.
  pub commit: String,
  /// The file relative to the repository, with `/` between folders.
  pub file: String,
  pub warning: Option<String>,
}

/// Reads the link's commit and path for a file of the working tree. The file has to be part of HEAD.
pub fn permalink_source(file: &Path) -> Result<PermalinkSource, String> {
  let message = |error: git2::Error| error.message().to_owned();
  let repository = Repository::discover(file.parent().ok_or("The file has no folder.")?).map_err(message)?;
  let workdir = repository.workdir().ok_or("This repository has no working tree.")?;
  let canonical = |path: &Path| path.canonicalize().map_err(|error| error.to_string());
  let relative = canonical(file)?.strip_prefix(canonical(workdir)?).map_err(|_| "The file is outside the repository.")?.to_path_buf();
  let head = repository.head().and_then(|head| head.peel_to_commit()).map_err(message)?;
  let entry = head.tree().map_err(message)?.get_path(&relative).map_err(|_| "Commit the file first: it is not part of HEAD.")?;
  let current = git2::Oid::hash_file(git2::ObjectType::Blob, file).map_err(message)?;
  // A branch of the remote that reaches HEAD means the service has the commit.
  let pushed = repository.branches(Some(BranchType::Remote)).map_err(message)?.flatten().any(|(branch, _)| {
    branch.get().peel_to_commit().is_ok_and(|tip| tip.id() == head.id() || repository.graph_descendant_of(tip.id(), head.id()).unwrap_or(false))
  });
  let warning = if !pushed {
    Some("This commit is not pushed yet, so the link will not work until it is.".into())
  } else if current != entry.id() {
    Some("The file has local changes, so the link may show other lines.".into())
  } else {
    None
  };
  let file = relative.components().map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
  Ok(PermalinkSource { commit: head.id().to_string(), file, warning })
}
