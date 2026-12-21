//! Changes to the working tree a person asks for: discarding, and creating or switching branches.

use crate::*;
use git2::{build::CheckoutBuilder, Repository};
use std::path::{Path, PathBuf};

/// Throws away every change to one file (staged and unstaged) and cannot be undone. A file that is in the last commit
/// goes back to its committed content, also when it was deleted; a file that is not (a new one) is removed from the index
/// and from the disk. `file` is relative to the repository.
pub fn discard_changes(path: &Path, file: &Path) -> Result<(), String> {
  match discard_many(path, &[file.to_path_buf()])?.pop() {
    Some((_, error)) => Err(error),
    None => Ok(()),
  }
}

/// Throws away the changes to many files at once, like [`discard_changes`] does for one: the repository is opened once, the committed
/// files are restored in one checkout and the new ones leave the index in one write, so thousands of files take a moment and not
/// minutes. Returns the files that could not be discarded with why; an `Err` means nothing was tried (a merge is running, say).
pub fn discard_many(path: &Path, files: &[PathBuf]) -> Result<Vec<(PathBuf, String)>, String> {
  let repository = Repository::discover(path).map_err(|error| error.message().to_string())?;
  operation::require_idle(&repository)?;
  let workdir = repository.workdir().ok_or("The repository has no working folder.")?.to_path_buf();
  // Nothing is touched when one of the paths points out of the repository.
  commit::validate_paths(files)?;
  let tree = repository.head().ok().and_then(|head| head.peel_to_tree().ok());
  let (committed, new): (Vec<&PathBuf>, Vec<&PathBuf>) = files.iter().partition(|file| tree.as_ref().is_some_and(|tree| tree.get_path(file).is_ok()));
  let mut failed = Vec::new();
  if !committed.is_empty() {
    let mut checkout = CheckoutBuilder::new();
    checkout.force();
    for file in &committed {
      // A path libgit2 refuses (one with a NUL byte) matches nothing, so the result is ignored.
      let _ = checkout.path(file);
    }
    if let Err(error) = repository.checkout_head(Some(&mut checkout)) {
      let message = error.message().to_string();
      failed.extend(committed.iter().map(|file| ((*file).clone(), message.clone())));
    }
  }
  if !new.is_empty() {
    let mut index = repository.index().map_err(|error| error.message().to_string())?;
    let mut changed = false;
    for file in &new {
      if index.get_path(file, 0).is_some() && index.remove_path(file).is_ok() {
        changed = true;
      }
    }
    if changed {
      index.write().map_err(|error| error.message().to_string())?;
    }
    let mut folders = std::collections::BTreeSet::new();
    for file in &new {
      // A folder that became a symbolic link since the list was read must not lead the removal elsewhere.
      let target = match commit::confined(&workdir, file) {
        Ok(target) => target,
        Err(error) => {
          failed.push(((*file).clone(), error));
          continue;
        }
      };
      match std::fs::remove_file(target) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
          failed.push(((*file).clone(), format!("Could not remove {}: {error}", file.display())))
        }
        _ => {
          if let Some(parent) = file.parent().filter(|parent| !parent.as_os_str().is_empty()) {
            folders.insert(parent.to_path_buf());
          }
        }
      }
    }
    // A folder that only held new files is gone with them (as `git clean -d` does), so the tree does not keep empty folders. A folder
    // that still holds something stays: removing it fails. A folder sorts before the ones inside it, so the deepest come out first.
    while let Some(folder) = folders.pop_last() {
      if std::fs::remove_dir(workdir.join(&folder)).is_ok() {
        if let Some(parent) = folder.parent().filter(|parent| !parent.as_os_str().is_empty()) {
          folders.insert(parent.to_path_buf());
        }
      }
    }
  }
  Ok(failed)
}

/// The local branches of the repository containing `path`, sorted by name (the current one is not moved to the front).
pub fn branches(path: &Path) -> Result<Vec<String>, String> {
  let repository = Repository::discover(path).map_err(|error| error.message().to_string())?;
  let mut names: Vec<String> = repository
    .branches(Some(git2::BranchType::Local))
    .map_err(|error| error.message().to_string())?
    .filter_map(Result::ok)
    .filter_map(|(branch, _)| branch.name().ok().map(str::to_string))
    .collect();
  names.sort_by_key(|name| name.to_lowercase());
  Ok(names)
}

/// Whether a branch called `name` (already trimmed) could be created now; gives the repository when it can.
pub fn check_new_branch(path: &Path, name: &str) -> Result<Repository, String> {
  if name.is_empty() {
    return Err("Enter a branch name.".into());
  }
  if !git2::Branch::name_is_valid(name).unwrap_or(false) {
    return Err(format!("\"{name}\" is not a valid branch name."));
  }
  let repository = Repository::discover(path).map_err(|error| error.message().to_string())?;
  operation::require_idle(&repository)?;
  if repository.find_branch(name, git2::BranchType::Local).is_ok() {
    return Err(format!("A branch named {name} already exists."));
  }
  Ok(repository)
}

/// Creates a branch at the current commit and switches to it, like `git switch -c`. The changes in the working tree come along.
/// In a repository without commits the branch just becomes the name of the unborn one.
pub fn create_branch(path: &Path, name: &str) -> Result<(), String> {
  let name = name.trim();
  let repository = check_new_branch(path, name)?;
  match repository.head().ok().and_then(|head| head.peel_to_commit().ok()) {
    Some(commit) => {
      repository.branch(name, &commit, false).map_err(|error| error.message().to_string())?;
    }
    None => return repository.set_head(&format!("refs/heads/{name}")).map_err(|error| error.message().to_string()),
  }
  repository.set_head(&format!("refs/heads/{name}")).map_err(|error| error.message().to_string())
}

/// Switches to an existing local branch, like `git switch`. Changes that the switch would overwrite stop it: nothing is
/// forced, nothing is lost.
pub fn switch_branch(path: &Path, name: &str) -> Result<(), String> {
  let repository = Repository::discover(path).map_err(|error| error.message().to_string())?;
  operation::require_idle(&repository)?;
  worktrees::require_branch_available(&repository, name)?;
  // A branch only a remote has gets a local branch that follows it, like `git switch` does.
  if repository.find_branch(name, git2::BranchType::Local).is_err() {
    branch::track_remote_branch(&repository, name)?;
  }
  let branch = repository.find_branch(name, git2::BranchType::Local).map_err(|_| format!("There is no branch named {name}."))?;
  let commit = branch.get().peel_to_commit().map_err(|error| error.message().to_string())?;
  let mut checkout = CheckoutBuilder::new();
  checkout.safe();
  repository.checkout_tree(commit.as_object(), Some(&mut checkout)).map_err(|error| {
    if error.code() == git2::ErrorCode::Conflict {
      format!("{SWITCH_OVERWRITE} {name}. Commit or discard them first.")
    } else {
      error.message().to_string()
    }
  })?;
  repository.set_head(&format!("refs/heads/{name}")).map_err(|error| error.message().to_string())
}
