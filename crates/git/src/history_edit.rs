//! Explicit history rewrites in one working tree.

use crate::commit_actions::{failure, git};
use git2::{Oid, Repository};
use std::path::Path;

/// The reference and commit displayed when the user opens a history confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryHead {
  reference: String,
  id: Oid,
}

impl HistoryHead {
  /// Present the expected HEAD in a confirmation or stale-state diagnostic.
  pub fn label(&self) -> String {
    self.reference.strip_prefix("refs/heads/").map(str::to_owned).unwrap_or_else(|| format!("detached HEAD at {:.7}", self.id.to_string()))
  }
}

/// Identify the current branch or detached HEAD along with its commit.
fn read_head(repository: &Repository) -> Result<HistoryHead, String> {
  let head = repository.head().map_err(|error| error.to_string())?;
  let id = head.peel_to_commit().map_err(|error| error.to_string())?.id();
  let reference = if head.is_branch() { head.name().map_err(|error| error.to_string())?.to_owned() } else { "HEAD".into() };
  Ok(HistoryHead { reference, id })
}

/// Read the reference and commit that the history UI must confirm.
pub fn history_head(path: &Path) -> Result<HistoryHead, String> {
  let repository = Repository::discover(path).map_err(|error| error.to_string())?;
  read_head(&repository)
}

/// Reopen and revalidate the repository before acting on an earlier confirmation.
fn checked_repository(path: &Path, expected: &HistoryHead) -> Result<Repository, String> {
  let repository = Repository::discover(path).map_err(|error| error.to_string())?;
  crate::operation::require_idle(&repository)?;
  if read_head(&repository)? != *expected {
    return Err("HEAD changed after you opened the confirmation. Review the new history before trying again.".into());
  }
  Ok(repository)
}

/// Select how much of the reference, index, and working tree a reset may update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetMode {
  Soft,
  Mixed,
  Hard,
}

/// Reset using the confirmed mode and reject a stale HEAD snapshot.
pub fn reset_to_commit(path: &Path, expected: &HistoryHead, id: &str, mode: ResetMode) -> Result<(), String> {
  let repository = checked_repository(path, expected)?;
  let id = Oid::from_str(id).map_err(|error| error.to_string())?;
  let commit = repository.find_commit(id).map_err(|error| error.to_string())?;
  let option = match mode {
    ResetMode::Soft => "--soft",
    ResetMode::Mixed => "--mixed",
    ResetMode::Hard => "--hard",
  };
  let output = git(path, &["reset", option, &commit.id().to_string(), "--"])?;
  if !output.status.success() {
    return Err(failure(&output, "Git could not reset to the commit."));
  }
  Ok(())
}

/// Replay commits onto the selected target and report whether Git needs further input.
pub fn rebase_onto(path: &Path, expected: &HistoryHead, branch: &str, remote: Option<&str>) -> Result<crate::Operation, String> {
  let repository = checked_repository(path, expected)?;
  if !expected.reference.starts_with("refs/heads/") {
    return Err("Switch to a local branch before starting a rebase.".into());
  }
  let base = match remote {
    Some(remote) => format!("refs/remotes/{remote}/{branch}"),
    None => format!("refs/heads/{branch}"),
  };
  if base == expected.reference {
    return Err("Choose another branch as the rebase base.".into());
  }
  let upstream = repository.find_reference(&base).and_then(|reference| reference.peel_to_commit()).map_err(|error| error.to_string())?;
  // Native Git checks tracked/index changes and refuses to overwrite obstructing untracked files.
  let output = git(path, &["rebase", "--no-autostash", "--no-update-refs", "--rebase-merges", "--", &upstream.id().to_string()])?;
  let operation = crate::operation(path)?;
  if !output.status.success() && operation != crate::Operation::Rebase {
    return Err(failure(&output, "Git could not rebase the branch."));
  }
  Ok(operation)
}

/// One commit in the oldest-first range used to construct an interactive rebase.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RewriteCommit {
  pub id: Oid,
  pub summary: String,
}

/// A linear suffix of the current branch and the HEAD against which it was prepared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitSequence {
  pub head: HistoryHead,
  pub commits: Vec<RewriteCommit>,
  base: Option<Oid>,
}

/// Read the selected commit through HEAD, rejecting merges and commits outside the branch's linear suffix.
pub fn commit_sequence(path: &Path, selected: &str) -> Result<CommitSequence, String> {
  let repository = Repository::discover(path).map_err(|error| error.to_string())?;
  crate::operation::require_idle(&repository)?;
  let head = read_head(&repository)?;
  if !head.reference.starts_with("refs/heads/") {
    return Err("Switch to a local branch before editing commit history.".into());
  }
  let selected = Oid::from_str(selected).map_err(|error| error.to_string())?;
  let mut id = head.id;
  let mut commits = Vec::new();
  // Following one parent preserves the exact replay range. Never flatten a merge implicitly.
  let base = loop {
    let commit = repository.find_commit(id).map_err(|error| error.to_string())?;
    if commit.parent_count() > 1 {
      return Err("Choose a range after the most recent merge commit.".into());
    }
    let parent = commit.parent_id(0).ok();
    commits.push(RewriteCommit { id, summary: commit.summary().ok().flatten().unwrap_or("(No commit message)").to_owned() });
    if id == selected {
      break parent;
    }
    id = parent.ok_or("The selected commit is outside the current branch history.")?;
  };
  commits.reverse();
  Ok(CommitSequence { head, commits, base })
}

/// Replay the confirmed permutation and combine marked commits with their preceding commit.
pub fn rewrite_commit_sequence(path: &Path, sequence: &CommitSequence, rows: &[(String, bool)]) -> Result<crate::Operation, String> {
  use std::collections::HashSet;
  use std::fmt::Write as _;
  use std::process::{Command, Stdio};

  let repository = checked_repository(path, &sequence.head)?;
  // Require every original commit exactly once, so a malformed plan cannot drop history.
  let original: HashSet<_> = sequence.commits.iter().map(|commit| commit.id).collect();
  let proposed: HashSet<_> = rows.iter().map(|(id, _)| Oid::from_str(id).map_err(|error| error.to_string())).collect::<Result<_, _>>()?;
  if rows.len() != original.len() || original != proposed || rows.first().is_none_or(|(_, squash)| *squash) {
    return Err("The plan must include every commit once and start with a commit to keep.".into());
  }
  let oldest = sequence.commits.first().ok_or("Choose at least one commit to edit.")?;
  if commit_sequence(path, &oldest.id.to_string())? != *sequence {
    return Err("The branch history changed. Open the operation again.".into());
  }
  let mut todo = String::new();
  for (id, squash) in rows {
    let id = Oid::from_str(id).map_err(|error| error.to_string())?;
    let operation = if *squash { "squash" } else { "pick" };
    writeln!(todo, "{operation} {id}").map_err(|error| error.to_string())?;
  }

  // Pass the todo through a private file and a fixed editor command. No subject or path becomes shell code.
  let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
  let todo_path = directory.path().join("todo");
  std::fs::write(&todo_path, todo).map_err(|error| error.to_string())?;
  let mut command = Command::new("git");
  crate::shell_path::apply(&mut command);
  command.arg("-C").arg(path).args([
    "-c",
    "rebase.missingCommitsCheck=error",
    "rebase",
    "--interactive",
    "--no-autosquash",
    "--no-autostash",
    "--no-update-refs",
    "--no-rebase-merges",
    "--no-fork-point",
    "--reapply-cherry-picks",
    "--empty=keep",
  ]);
  if let Some(base) = sequence.base {
    command.arg(base.to_string());
  } else {
    command.arg("--root");
  }
  // Existing rebase Continue/Skip/Abort actions handle conflicts and message editing uses Git's combined message.
  if read_head(&repository)? != sequence.head {
    return Err("HEAD changed after you opened the confirmation. Review the new history before trying again.".into());
  }
  let output = command
    .env("GIT_SEQUENCE_EDITOR", r#"sh -c 'cat "$COMMIT_SEQUENCE_TODO" > "$1"' sh"#)
    .env("COMMIT_SEQUENCE_TODO", todo_path)
    .env("GIT_EDITOR", "true")
    .env("GIT_TERMINAL_PROMPT", "0")
    .stdin(Stdio::null())
    .output()
    .map_err(|error| format!("Could not run git: {error}"))?;
  let operation = crate::operation(path)?;
  if !output.status.success() && operation != crate::Operation::Rebase {
    return Err(failure(&output, "Git could not rewrite the commit sequence."));
  }
  Ok(operation)
}
