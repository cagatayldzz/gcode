//! Submodules: which a repository has and where each stands, and bringing them to the commit the repository records.

use git2::{Repository, SubmoduleStatus};
use std::{path::Path, process::Stdio};

/// Where a submodule stands compared with what the repository records.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubmoduleState {
  /// Not cloned yet.
  Missing,
  /// At the recorded commit with no local changes.
  Clean,
  /// Checked out at another commit than the recorded one.
  Moved,
  /// Has uncommitted changes of its own.
  Dirty,
}

/// One submodule.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SubmoduleInfo {
  pub name: String,
  /// Where it lives, relative to the repository.
  pub path: String,
  pub url: String,
  pub state: SubmoduleState,
}

/// Lists the submodules of the repository at `path`; none when it has none.
pub fn submodules(path: &Path) -> Result<Vec<SubmoduleInfo>, String> {
  let message = |error: git2::Error| error.message().to_owned();
  let repository = Repository::discover(path).map_err(message)?;
  let mut found = Vec::new();
  for module in repository.submodules().map_err(message)? {
    let name = module.name().unwrap_or_default().to_owned();
    let status = repository.submodule_status(&name, git2::SubmoduleIgnore::None).map_err(message)?;
    let state = if status.contains(SubmoduleStatus::WD_UNINITIALIZED) || !status.contains(SubmoduleStatus::IN_WD) {
      SubmoduleState::Missing
    } else if status.intersects(SubmoduleStatus::WD_MODIFIED) {
      SubmoduleState::Moved
    } else if status.intersects(SubmoduleStatus::WD_INDEX_MODIFIED | SubmoduleStatus::WD_WD_MODIFIED | SubmoduleStatus::WD_UNTRACKED) {
      SubmoduleState::Dirty
    } else {
      SubmoduleState::Clean
    };
    found.push(SubmoduleInfo {
      name,
      path: module.path().to_string_lossy().into_owned(),
      url: module.url().ok().flatten().map(str::to_owned).unwrap_or_default(),
      state,
    });
  }
  Ok(found)
}

/// Clones the missing submodules and checks each at its recorded commit (`git submodule update --init --recursive`). A submodule with
/// local changes is not overwritten by Git. Runs with the user's own Git credentials, never prompting.
pub fn update_submodules(path: &Path) -> Result<(), String> {
  // Each submodule brings a configuration of its own, which the guard does not read, so this waits for trust.
  if !crate::guard::is_trusted(path) {
    return Err("Submodules run what their own configuration names. Run Trust This Project, then update them.".into());
  }
  let mut command = crate::guard::git_command(path)?;
  command.args(["submodule", "update", "--init", "--recursive"]).env("GIT_TERMINAL_PROMPT", "0").stdin(Stdio::null());
  let output = crate::cancel::output(&mut command)?;
  if output.status.success() {
    Ok(())
  } else {
    Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
  }
}
