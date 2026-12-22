//! Management of native Git linked worktrees.

use crate::{
  commit::git_path,
  commit_actions::{failure, git},
};
use git2::{Oid, Repository};
use std::{
  ffi::OsStr,
  path::{Path, PathBuf},
};

/// A registered checkout with the branch and status needed by the worktree manager.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
  pub path: PathBuf,
  pub branch: Option<String>,
  pub main: bool,
  pub locked: bool,
  pub prunable: bool,
}

/// List the main checkout and linked worktrees registered by Git.
pub fn worktrees(root: &Path) -> Result<Vec<Worktree>, String> {
  let output = git(root, &["worktree", "list", "--porcelain", "-z"])?;
  if !output.status.success() {
    return Err(failure(&output, "Git could not list worktrees."));
  }
  let mut trees: Vec<Worktree> = Vec::new();
  for field in output.stdout.split(|byte| *byte == 0) {
    if let Some(path) = field.strip_prefix(b"worktree ") {
      // Stop on invalid paths so the remaining fields cannot attach to the wrong checkout.
      let path = git_path(path).ok_or("Git returned an invalid worktree path.")?;
      trees.push(Worktree { path: PathBuf::from(path), branch: None, main: trees.is_empty(), locked: false, prunable: false });
    } else if let Some(tree) = trees.last_mut() {
      if let Some(branch) = field.strip_prefix(b"branch refs/heads/") {
        tree.branch = Some(String::from_utf8_lossy(branch).into_owned());
      }
      tree.locked |= field == b"locked" || field.starts_with(b"locked ");
      tree.prunable |= field == b"prunable" || field.starts_with(b"prunable ");
    }
  }
  Ok(trees)
}

/// Reject a branch already checked out in another worktree.
pub(crate) fn require_branch_available(repository: &Repository, branch: &str) -> Result<(), String> {
  if !repository.is_worktree() && repository.worktrees().map_err(|error| error.to_string())?.is_empty() {
    return Ok(());
  }
  let active = repository.workdir().ok_or("The repository has no working folder.")?.canonicalize().map_err(|error| error.to_string())?;
  for tree in worktrees(&active)? {
    if tree.branch.as_deref() == Some(branch) && tree.path.canonicalize().ok().as_ref() != Some(&active) {
      return Err(format!("{branch} is checked out in {}. Open that worktree to use it.", tree.path.display()));
    }
  }
  Ok(())
}

/// Resolve the source checkout's HEAD for a new worktree or agent review.
pub fn head_commit_id(root: &Path) -> Result<String, String> {
  let repository = Repository::discover(root).map_err(|error| error.to_string())?;
  crate::operation::require_idle(&repository)?;
  repository.head().and_then(|head| head.peel_to_commit()).map(|commit| commit.id().to_string()).map_err(|error| error.to_string())
}

/// The commit a local branch points at, to start a new worktree from it.
pub fn branch_commit_id(root: &Path, branch: &str) -> Result<String, String> {
  let repository = Repository::discover(root).map_err(|error| error.to_string())?;
  let found = repository.find_branch(branch, git2::BranchType::Local).map_err(|error| error.to_string())?;
  found.get().peel_to_commit().map(|commit| commit.id().to_string()).map_err(|error| error.to_string())
}

/// Create the checkout for an existing branch at the requested path.
pub fn add_worktree(root: &Path, path: &Path, branch: &str) -> Result<PathBuf, String> {
  create_worktree(root, path, branch, None)
}

/// Start a new branch and linked checkout from an explicit base commit.
pub fn add_worktree_at_commit(root: &Path, path: &Path, branch: &str, base: &str) -> Result<PathBuf, String> {
  create_worktree(root, path, branch, Some(base))
}

/// Start a linked checkout at a commit without a branch; `branch_changes` makes one once there is something to keep.
pub fn add_detached_worktree(root: &Path, path: &Path, base: &str) -> Result<PathBuf, String> {
  require_new_folder(path)?;
  let repository = Repository::discover(root).map_err(|error| error.to_string())?;
  crate::operation::require_idle(&repository)?;
  let id = Oid::from_str(base).map_err(|error| error.to_string())?;
  let start = repository.find_commit(id).map_err(|error| error.to_string())?.id().to_string();
  let output = git(root, &["worktree".as_ref(), "add".as_ref(), "--detach".as_ref(), "--".as_ref(), path.as_os_str(), start.as_ref()])?;
  if !output.status.success() {
    return Err(failure(&output, "Git could not create the worktree."));
  }
  Ok(path.canonicalize().unwrap_or_else(|_| path.to_path_buf()))
}

/// The local changes of a checkout as Git lists them, to tell later whether anything was touched.
pub fn local_changes(folder: &Path) -> Result<String, String> {
  let output = git(folder, &["status", "--porcelain", "--untracked-files=all"])?;
  if !output.status.success() {
    return Err(failure(&output, "Git could not check the worktree."));
  }
  Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Puts a detached worktree on a new branch if it moved away from where it started: a new commit, other local changes than
/// `baseline`, or `written` says files were edited. Returns whether the worktree is on a branch now. A taken name gets a number.
pub fn branch_changes(folder: &Path, name: &str, base: &str, baseline: &str, written: bool) -> Result<bool, String> {
  let repository = Repository::open(folder).map_err(|error| error.to_string())?;
  // The assistant, or the user in a terminal, may have made a branch already.
  if !repository.head_detached().map_err(|error| error.to_string())? {
    return Ok(true);
  }
  let head = head_commit_id(folder)?;
  if !written && head == base && local_changes(folder)? == baseline {
    return Ok(false);
  }
  let mut branch = name.to_string();
  let mut number = 1;
  while repository.find_branch(&branch, git2::BranchType::Local).is_ok() {
    number += 1;
    branch = format!("{name}-{number}");
  }
  // Switching to a new branch at the same commit keeps every local change in place.
  let output = git(folder, &["switch", "--create", &branch])?;
  if !output.status.success() {
    return Err(failure(&output, "Git could not create the branch."));
  }
  Ok(true)
}

/// A worktree needs an absolute folder that does not exist yet.
fn require_new_folder(path: &Path) -> Result<(), String> {
  if !path.is_absolute() || path.file_name().is_none() {
    return Err("Enter an absolute path to a new worktree folder.".into());
  }
  if path.symlink_metadata().is_ok() {
    return Err("The worktree folder already exists. Choose a new folder.".into());
  }
  Ok(())
}

/// Validate the destination and pass branch creation or checkout arguments to Git.
fn create_worktree(root: &Path, path: &Path, branch: &str, base: Option<&str>) -> Result<PathBuf, String> {
  require_new_folder(path)?;
  if !git2::Branch::name_is_valid(branch).unwrap_or(false) || branch.starts_with('-') {
    return Err("Enter a valid local branch name.".into());
  }
  let repository = Repository::discover(root).map_err(|error| error.to_string())?;
  crate::operation::require_idle(&repository)?;
  let exists = match repository.find_branch(branch, git2::BranchType::Local) {
    Ok(_) => true,
    Err(error) if error.code() == git2::ErrorCode::NotFound => false,
    Err(error) => return Err(error.to_string()),
  };
  let start = match base {
    Some(_) if exists => return Err(format!("A branch named {branch} already exists.")),
    Some(base) => {
      let id = Oid::from_str(base).map_err(|error| error.to_string())?;
      repository.find_commit(id).map_err(|error| error.to_string())?.id().to_string()
    }
    None => if exists { branch } else { "HEAD" }.to_owned(),
  };
  let mut arguments: Vec<&OsStr> = vec![OsStr::new("worktree"), OsStr::new("add"), OsStr::new("--no-guess-remote")];
  if !exists {
    arguments.extend([OsStr::new("-b"), OsStr::new(branch)]);
  }
  arguments.extend([OsStr::new("--"), path.as_os_str(), OsStr::new(&start)]);
  let output = git(root, &arguments)?;
  if !output.status.success() {
    return Err(failure(&output, "Git could not create the worktree."));
  }
  Ok(path.canonicalize().unwrap_or_else(|_| path.to_path_buf()))
}

/// Revalidate the selected worktree before asking Git to remove its checkout.
pub fn remove_worktree(root: &Path, expected: &Worktree) -> Result<(), String> {
  let repository = Repository::discover(root).map_err(|error| error.to_string())?;
  let active = repository.workdir().ok_or("The repository has no working folder.")?;
  let trees = worktrees(root)?;
  let tree = trees.iter().find(|tree| *tree == expected).ok_or("The worktree changed. Refresh the list and try again.")?;
  if tree.main
    || tree.locked
    || tree.prunable
    || active.canonicalize().map_err(|error| error.to_string())? == tree.path.canonicalize().map_err(|error| error.to_string())?
  {
    return Err("Only an available, unlocked linked worktree outside the current project can be removed.".into());
  }
  let linked = Repository::open(&tree.path).map_err(|error| error.to_string())?;
  crate::operation::require_idle(&linked)?;
  // Include ignored files so generated or private local files cannot disappear with the folder.
  let status = git(&tree.path, &["status", "--porcelain", "--ignored", "--untracked-files=normal"])?;
  if !status.status.success() {
    return Err(failure(&status, "Git could not check the worktree before removing it."));
  }
  if !status.stdout.is_empty() {
    return Err("Move, commit, or clean up local files in the worktree before removing it.".into());
  }
  let output = git(root, &["worktree".as_ref(), "remove".as_ref(), "--".as_ref(), tree.path.as_os_str()])?;
  if !output.status.success() {
    return Err(failure(&output, "Git could not remove the worktree."));
  }
  Ok(())
}

/// The repository folder a linked worktree belongs to; `None` for anything else. Reads one small file, so it is cheap to ask.
pub fn worktree_parent(path: &Path) -> Option<PathBuf> {
  let link = std::fs::read_to_string(path.join(".git")).ok()?;
  let (root, _) = link.strip_prefix("gitdir:")?.trim().split_once("/.git/worktrees/")?;
  Some(PathBuf::from(root))
}
