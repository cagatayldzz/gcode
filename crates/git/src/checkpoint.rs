//! Snapshots of the working tree that can be put back, file by file. A snapshot is a commit under a reference of its own, so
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

/// Puts `files` (absolute) back to how the checkpoint at `reference` has them; one it does not have is removed. Files outside
/// the repository are left alone. Returns those that differed and were changed.
pub fn restore_checkpoint(path: &Path, reference: &str, files: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
  let repository = Repository::discover(path).map_err(message)?;
  let root = workdir(&repository)?;
  let settled = root.canonicalize().map_err(|error| error.to_string())?;
  let commit = repository.find_reference(reference).and_then(|reference| reference.peel_to_commit()).map_err(message)?;
  let tree = commit.tree().map_err(message)?;
  let mut changed = Vec::new();
  for file in files {
    // The folder may be named through a link, so the file's own folder is resolved too; the file itself may be gone.
    let resolved = file.parent().and_then(|folder| folder.canonicalize().ok()).zip(file.file_name()).map(|(folder, name)| folder.join(name));
    let inside = file.strip_prefix(&root).or_else(|_| resolved.as_deref().unwrap_or(file).strip_prefix(&settled));
    let Ok(relative) = inside else { continue };
    // A path that climbs out of the repository is nothing of it.
    if relative.components().any(|part| !matches!(part, std::path::Component::Normal(_))) {
      continue;
    }
    let target = root.join(relative);
    match tree.get_path(relative) {
      Ok(entry) => {
        // Compared as Git would store it, so that line ending settings do not count as a change.
        if target.is_file() && repository.blob_path(&target).is_ok_and(|id| id == entry.id()) {
          continue;
        }
        let mut command = git_command(&root)?;
        command.args(["--literal-pathspecs", "restore", "--worktree"]).arg(format!("--source={}", commit.id())).arg("--").arg(relative);
        output(command)?;
      }
      Err(_) if target.is_file() || target.is_symlink() => std::fs::remove_file(&target).map_err(|error| error.to_string())?,
      Err(_) => continue,
    }
    changed.push(file.clone());
  }
  Ok(changed)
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
