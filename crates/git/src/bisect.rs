//! Bisect: finding the commit that introduced a problem by testing the commit Git picks between a good and a bad one, until one
//! is left. Each step is an explicit call; `reset` goes back to where the search started.

use crate::commit_actions::git;
use git2::Repository;
use std::path::Path;

/// What the tester found at the checked-out commit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mark {
  Good,
  Bad,
  /// It cannot be tested; Git picks another.
  Skip,
}

impl Mark {
  /// Git's subcommand for the verdict.
  fn command(self) -> &'static str {
    match self {
      Self::Good => "good",
      Self::Bad => "bad",
      Self::Skip => "skip",
    }
  }
}

/// Where a search stands.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Bisect {
  /// The checked-out commit: its short id and subject.
  pub current: String,
  /// What Git said last: how many steps remain, or which commit is the first bad one.
  pub message: String,
}

/// Run one bisect subcommand and give what Git printed.
fn run(path: &Path, arguments: &[&str]) -> Result<String, String> {
  let output = git(path, arguments)?;
  let printed = String::from_utf8_lossy(&output.stdout).trim().to_owned();
  if output.status.success() {
    Ok(printed)
  } else {
    let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Err(if error.is_empty() { printed } else { error })
  }
}

/// The checked-out commit of a search, with what Git last said.
fn state(path: &Path, message: String) -> Result<Bisect, String> {
  Ok(Bisect { current: run(path, &["log", "-1", "--format=%h %s"])?, message })
}

/// The first bad commit a running search has found, as `[id] subject`. Read from the search's log, so it is still known after
/// the program that found it was closed.
pub fn bisect_found(path: &Path) -> Option<String> {
  let log = std::fs::read_to_string(crate::git_directory(path)?.join("BISECT_LOG")).ok()?;
  // Git 2.56 put quotes around the term, so both spellings are read.
  log.lines().find_map(|line| {
    let finding = line.strip_prefix("# first ")?;
    finding.strip_prefix("bad commit: ").or_else(|| finding.strip_prefix("'bad' commit: ")).map(str::to_owned)
  })
}

/// Whether a search is running, and if so where it is.
pub fn bisect_state(path: &Path) -> Result<Option<Bisect>, String> {
  let repository = Repository::discover(path).map_err(|error| error.message().to_owned())?;
  if repository.state() != git2::RepositoryState::Bisect {
    return Ok(None);
  }
  state(path, "Test this commit, then say whether it has the problem.".into()).map(Some)
}

/// Starts a search between a commit that has the problem and an older one that does not, and checks out the one to test first.
/// The working tree must be clean, since Git checks out other commits.
pub fn bisect_start(path: &Path, bad: &str, good: &str) -> Result<Bisect, String> {
  let repository = Repository::discover(path).map_err(|error| error.message().to_owned())?;
  crate::operation::require_idle(&repository)?;
  if crate::quick_status(path).is_some_and(|(changed, _)| changed > 0) {
    return Err("Commit or stash your changes before a bisect: it checks out other commits.".into());
  }
  // Resolved first, so that a revision typed by the user can never be read as an option.
  let resolve = |name: &str| {
    repository
      .revparse_single(name.trim())
      .and_then(|object| object.peel_to_commit())
      .map(|commit| commit.id().to_string())
      .map_err(|_| format!("There is no commit named {}.", name.trim()))
  };
  let (bad, good) = (resolve(bad)?, resolve(good)?);
  match run(path, &["bisect", "start", &bad, &good, "--"]) {
    Ok(message) => state(path, message),
    Err(error) => {
      // A refused start (the good commit is not older, say) must not leave a half-started search.
      let _ = run(path, &["bisect", "reset"]);
      Err(error)
    }
  }
}

/// Records the verdict for the checked-out commit and moves on.
pub fn bisect_mark(path: &Path, mark: Mark) -> Result<Bisect, String> {
  if bisect_state(path)?.is_none() {
    return Err("No bisect is running.".into());
  }
  let message = run(path, &["bisect", mark.command()])?;
  state(path, message)
}

/// Ends the search and returns to where it started.
pub fn bisect_reset(path: &Path) -> Result<(), String> {
  run(path, &["bisect", "reset"]).map(|_| ())
}
