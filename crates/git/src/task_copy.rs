//! A separate checkout of the repository for work that must not write where others do.

use crate::guard::git_command;
use std::path::Path;
use std::process::Command;

/// Runs a prepared `git` command, giving what it said went wrong.
fn run(mut command: Command) -> Result<(), String> {
  let output = command.output().map_err(|error| error.to_string())?;
  match output.status.success() {
    true => Ok(()),
    false => Err(String::from_utf8_lossy(&output.stderr).trim().to_string()),
  }
}

/// Makes a worktree of the repository at `path` in `destination`, on no branch, holding the commit `revision` names.
pub fn add_copy(path: &Path, destination: &Path, revision: &str) -> Result<(), String> {
  let mut command = git_command(path)?;
  command.args(["worktree", "add", "--detach", "--quiet"]).arg(destination).arg(revision);
  run(command)
}

/// Removes a worktree made by [`add_copy`]. One with changes is kept, which the error says.
pub fn remove_copy(path: &Path, destination: &Path) -> Result<(), String> {
  let mut command = git_command(path)?;
  command.args(["worktree", "remove"]).arg(destination);
  run(command)
}
