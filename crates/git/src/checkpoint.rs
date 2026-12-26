//! Snapshots of the working tree that can be put back, file by file (see `restore.rs`). A snapshot is a commit under a reference of its own, so
//! nothing of it shows on a branch or is pushed, and the index and HEAD of the repository are never touched.

use crate::guard::git_command;
use git2::{Repository, Signature};
use std::path::{Path, PathBuf};
use std::process::Command;

/// A readable message for a libgit2 error.
fn message(error: git2::Error) -> String {
  error.message().to_string()
}

/// Runs a prepared `git` command and gives what it printed, or what it said went wrong.
fn output(mut command: Command) -> Result<String, String> {
  let output = command.output().map_err(|error| error.to_string())?;
  if !output.status.success() {
    return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
  }
  Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// The working folder of the repository that holds `path`.
fn workdir(repository: &Repository) -> Result<PathBuf, String> {
  repository.workdir().map(Path::to_owned).ok_or_else(|| "The repository has no working folder.".to_string())
}

/// Saves every file of the working tree that is not ignored under `reference`, such as `refs/app/checkpoints/a/1`.
pub fn take_checkpoint(path: &Path, reference: &str) -> Result<(), String> {
  let repository = Repository::discover(path).map_err(message)?;
  let root = workdir(&repository)?;
  // A copy of the index, so that unchanged files are not read again and the real one stays as the user staged it.
  let scratch = tempfile::tempdir().map_err(|error| error.to_string())?;
  let index = scratch.path().join("index");
  let current = repository.path().join("index");
  if current.is_file() {
    std::fs::copy(current, &index).map_err(|error| error.to_string())?;
  }
  let run = |arguments: &[&str]| {
    let mut command = git_command(&root)?;
    command.env("GIT_INDEX_FILE", &index).args(arguments);
    output(command)
  };
  run(&["add", "--all"])?;
  let tree = git2::Oid::from_str(&run(&["write-tree"])?).map_err(message)?;
  let tree = repository.find_tree(tree).map_err(message)?;
  // An identity of its own: the user may have none, and this commit is nobody's work.
  let signature = Signature::now("Checkpoint", "checkpoint@localhost").map_err(message)?;
  let head = repository.head().ok().and_then(|head| head.peel_to_commit().ok());
  let parents: Vec<&git2::Commit> = head.iter().collect();
  let commit = repository.commit(None, &signature, &signature, "Checkpoint", &tree, &parents).map_err(message)?;
  repository.reference(reference, commit, true, "checkpoint").map_err(message)?;
  Ok(())
}

/// Removes every checkpoint whose reference starts with `prefix`, which ends in `/`.
pub fn drop_checkpoints(path: &Path, prefix: &str) -> Result<(), String> {
  let repository = Repository::discover(path).map_err(message)?;
  let references = repository.references_glob(&format!("{prefix}*")).map_err(message)?;
  for reference in references {
    reference.map_err(message)?.delete().map_err(message)?;
  }
  Ok(())
}
