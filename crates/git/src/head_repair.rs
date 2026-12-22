//! A repository whose HEAD names a branch that does not exist, and the one step that puts it right.

use git2::{BranchType, ErrorCode, Repository};
use std::path::Path;

/// What makes HEAD point at a commit again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeadRepair {
  /// The repository has no commits at all: an empty first one creates the branch.
  FirstCommit,
  /// There are local branches, only not the one HEAD names.
  Switch(String),
  /// Only the remote has branches, `origin/main` say: a local branch that follows it is made.
  Track(String),
}

/// The step the repository needs; `None` when HEAD is fine or there is no repository to read.
pub fn head_repair(path: &Path) -> Option<HeadRepair> {
  let repository = Repository::discover(path).ok()?;
  // Only a missing branch is repaired here; anything else that is wrong with HEAD is left to the error that reports it.
  match repository.head() {
    Err(error) if matches!(error.code(), ErrorCode::UnbornBranch | ErrorCode::NotFound) => {}
    _ => return None,
  }
  if let Some(name) = preferred(&repository, BranchType::Local) {
    return Some(HeadRepair::Switch(name));
  }
  Some(preferred(&repository, BranchType::Remote).map_or(HeadRepair::FirstCommit, HeadRepair::Track))
}

/// The branch to go to: `main`, else `master`, else the first by name.
fn preferred(repository: &Repository, kind: BranchType) -> Option<String> {
  let mut names: Vec<String> = repository
    .branches(Some(kind))
    .ok()?
    .filter_map(Result::ok)
    .filter_map(|(branch, _)| branch.name().ok().map(str::to_string))
    // A remote's HEAD is only a pointer to one of its branches.
    .filter(|name| !name.ends_with("/HEAD"))
    .collect();
  names.sort_by_key(|name| {
    let short = name.rsplit('/').next().unwrap_or(name);
    (short != "main", short != "master", name.clone())
  });
  names.into_iter().next()
}

/// Carry out `repair` with the `git` program, so that the user's identity, hooks and signing apply.
pub fn repair_head(path: &Path, repair: &HeadRepair) -> Result<(), String> {
  // The repository may have changed since the button was drawn: never add a commit to one that has since got its own.
  if head_repair(path).as_ref() != Some(repair) {
    return Err("The repository has changed since it was read. Try again.".into());
  }
  let repository = Repository::discover(path).map_err(|error| error.message().to_string())?;
  super::operation::require_idle(&repository)?;
  let arguments: Vec<&str> = match repair {
    // `--only` with no paths leaves whatever is staged out of the commit, and staged.
    HeadRepair::FirstCommit => vec!["commit", "--allow-empty", "--only", "-m", "Initial commit"],
    HeadRepair::Switch(branch) => vec!["switch", branch],
    HeadRepair::Track(branch) => vec!["switch", "--track", branch],
  };
  let output = super::commit_actions::git(path, &arguments)?;
  if output.status.success() {
    Ok(())
  } else {
    Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
  }
}
