//! What someone who is away from the desktop needs beside the maintenance operations themselves: a name for the state they
//! were looking at, so that an action meant for it is refused once it moved, and a branch made without a checkout.

use crate::commit_actions::git;
use git2::{ObjectType, Oid, Repository};
use std::path::Path;

// Git's messages are already sentences.
fn message(error: git2::Error) -> String {
  error.message().to_owned()
}

// What a successful read-only command printed.
fn printed(path: &Path, arguments: &[&str]) -> Result<Vec<u8>, String> {
  let output = git(path, arguments)?;
  if output.status.success() {
    Ok(output.stdout)
  } else {
    Err(crate::commit_actions::failure(&output, "Git could not read the repository."))
  }
}

/// Changes when HEAD, the index, a tracked file, the set of untracked files, the unfinished operation or a bisect's record
/// does. The content of a file that stays untracked is not part of it; Git refuses to overwrite one by itself.
pub fn worktree_state(path: &Path) -> Result<String, String> {
  let repository = Repository::discover(path).map_err(message)?;
  let mut seen = format!("{:?}\n", repository.state()).into_bytes();
  // The branch and its commit, then what differs from it.
  seen.extend(printed(path, &["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=all"])?);
  if repository.head().is_ok() {
    seen.extend(printed(path, &["diff", "--binary", "--no-color", "--no-ext-diff", "--no-textconv", "HEAD"])?);
  }
  // A verdict that leaves the same commit checked out still adds to this record.
  seen.extend(std::fs::read(repository.path().join("BISECT_LOG")).unwrap_or_default());
  Oid::hash_object(ObjectType::Blob, &seen).map(|id| id.to_string()).map_err(message)
}

/// Where Git keeps the state of the repository around `path`; a linked worktree has its own.
pub fn git_directory(path: &Path) -> Option<std::path::PathBuf> {
  Some(Repository::discover(path).ok()?.path().to_owned())
}

/// What a tag's reference names: the tag object of an annotated one, else the commit.
pub fn tag_id(path: &Path, name: &str) -> Option<String> {
  let repository = Repository::discover(path).ok()?;
  let reference = repository.find_reference(&format!("refs/tags/{name}")).ok()?;
  reference.target().map(|id| id.to_string())
}

/// Makes a branch at commit `id` and leaves HEAD and the working tree as they are, which brings lost commits back into reach
/// without risking anything.
pub fn create_branch_at(path: &Path, id: &str, name: &str) -> Result<(), String> {
  let name = name.trim();
  if name.is_empty() {
    return Err("Enter a branch name.".into());
  }
  if !git2::Branch::name_is_valid(name).unwrap_or(false) {
    return Err(format!("\"{name}\" is not a valid branch name."));
  }
  let repository = Repository::discover(path).map_err(message)?;
  if repository.find_branch(name, git2::BranchType::Local).is_ok() {
    return Err(format!("A branch named {name} already exists."));
  }
  let commit = repository.find_commit(Oid::from_str(id).map_err(message)?).map_err(message)?;
  repository.branch(name, &commit, false).map(|_| ()).map_err(message)
}

/// Refuses while another Git operation is unfinished.
pub fn require_no_operation(path: &Path) -> Result<(), String> {
  let repository = Repository::discover(path).map_err(message)?;
  crate::operation::require_idle(&repository)
}

/// Whether the repository may run its own programs, such as hooks and submodule configurations.
pub fn is_trusted_repository(path: &Path) -> bool {
  crate::guard::is_trusted(path)
}
