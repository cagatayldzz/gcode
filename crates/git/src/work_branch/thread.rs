//! What a conversation's branch holds by itself, apart from the folder, and sending that work to any branch of `origin`. Both
//! start from the commit the work began at, so that nothing of other work is counted or sent.

use super::*;
use crate::{Change, ChangeKind, Credentials};
use git2::{Delta, DiffOptions};

/// One file the work of a branch changes, with how many lines it gained and lost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchChange {
  /// Listed like a change that is not staged, so that the same list can show it.
  pub change: Change,
  pub added: usize,
  pub removed: usize,
}

/// The commit the work of `branch` started from and the commit the branch is at.
fn work_range(repository: &Repository, branch: &str, base: &str) -> Result<(Oid, Oid), String> {
  let (head, tip) = merge_sides(repository, branch, base)?;
  Ok((super::aside::start_of(repository, tip, head, base)?, tip))
}

/// The files the work of `branch` changes, whatever the folder holds now.
pub fn branch_changes(path: &Path, branch: &str, base: &str) -> Result<Vec<BranchChange>, String> {
  let repository = Repository::discover(path).map_err(message)?;
  let (start, tip) = work_range(&repository, branch, base)?;
  let tree = |id: Oid| repository.find_commit(id).and_then(|commit| commit.tree()).map_err(message);
  let diff = repository.diff_tree_to_tree(Some(&tree(start)?), Some(&tree(tip)?), None).map_err(message)?;
  let mut changes = Vec::new();
  for (index, delta) in diff.deltas().enumerate() {
    let Some(file) = delta.new_file().path().or(delta.old_file().path()) else { continue };
    let kind = match delta.status() {
      Delta::Added => ChangeKind::New,
      Delta::Deleted => ChangeKind::Deleted,
      _ => ChangeKind::Modified,
    };
    // A binary file has no patch and no lines.
    let patch = git2::Patch::from_diff(&diff, index).map_err(message)?;
    let (added, removed) = match patch {
      Some(patch) => patch.line_stats().map(|(_, added, removed)| (added, removed)).map_err(message)?,
      None => (0, 0),
    };
    let change = Change { path: file.to_owned(), kind, staged: false, unstaged: true, from: None };
    changes.push(BranchChange { change, added, removed });
  }
  Ok(changes)
}

/// The patch of one file (relative to the repository) as the work of `branch` changes it, with the whole file around the changes.
pub fn branch_file_diff(path: &Path, branch: &str, base: &str, file: &Path) -> Result<String, String> {
  file_diff(path, branch, base, file, crate::diff::WHOLE_FILE)
}

/// The same with only a few lines around each change, for a reader that is sent a bounded amount.
pub fn branch_file_patch(path: &Path, branch: &str, base: &str, file: &Path) -> Result<String, String> {
  file_diff(path, branch, base, file, 3)
}

/// The patch of one file with `context` unchanged lines around each change.
fn file_diff(path: &Path, branch: &str, base: &str, file: &Path, context: u32) -> Result<String, String> {
  let repository = Repository::discover(path).map_err(message)?;
  let (start, tip) = work_range(&repository, branch, base)?;
  let tree = |id: Oid| repository.find_commit(id).and_then(|commit| commit.tree()).map_err(message);
  let mut options = DiffOptions::new();
  options.disable_pathspec_match(true).context_lines(context);
  // A path libgit2 refuses matches nothing, so the result is ignored.
  let _ = options.pathspec(file);
  let diff = repository.diff_tree_to_tree(Some(&tree(start)?), Some(&tree(tip)?), Some(&mut options)).map_err(message)?;
  crate::patch_text(&diff)
}

/// Sends the work of `branch` to `target` on `origin`, checking nothing out and moving no local branch. A target that does not
/// exist gets the branch as it is. On an existing one the work goes on top of what is there, as one commit where the target moved
/// away from where the work started. Conflicts change nothing, and the push never overwrites commits of the remote.
pub fn push_work(path: &Path, branch: &str, base: &str, target: &str, credentials: Option<&Credentials>) -> Result<(), String> {
  if !git2::Branch::name_is_valid(target).map_err(message)? {
    return Err(format!("{target} is not a valid branch name."));
  }
  // What the target holds is asked first, so that the work is put on its newest commit.
  crate::fetch(path, credentials, |_| {})?;
  let repository = Repository::discover(path).map_err(message)?;
  let (start, tip) = work_range(&repository, branch, base)?;
  let local = repository.find_branch(target, BranchType::Local).ok().and_then(|found| found.get().peel_to_commit().ok());
  let onto = remote_tip(&repository, target).or_else(|| local.map(|commit| commit.id()));
  let id = match onto {
    // The work sits right on the target, or the target is new: its commits go as they are.
    None => tip,
    Some(onto) if onto == start => tip,
    Some(onto) => {
      let commit = |id: Oid| repository.find_commit(id).map_err(message);
      let tree = |id: Oid| commit(id).and_then(|commit| commit.tree().map_err(message));
      let there = tree(onto)?;
      // Only what the work changed since it started is applied, not what its base has and the target lacks.
      let mut merged = repository.merge_trees(&tree(start)?, &there, &tree(tip)?, None).map_err(message)?;
      let conflicts = conflicting(&merged)?;
      if !conflicts.is_empty() {
        return Err(format!("{branch} conflicts with {target} in {}. Nothing was changed.", names(&conflicts)));
      }
      let result = merged.write_tree_to(&repository).map_err(message)?;
      if result == there.id() {
        return Err(format!("{target} already has this work."));
      }
      let text = squash_message(&repository, &[start], tip, branch)?;
      commit_tree(&repository, path, result, &[onto], &text)?
    }
  };
  // Without force, so a target that moved meanwhile refuses the push.
  let refspec = format!("{id}:refs/heads/{target}");
  let pushed = crate::with_login(path, credentials, |credentials| {
    crate::finish(crate::run_git(path, &["push", "origin", &refspec], credentials, |_| {})?, "git push failed.")
  });
  // A lost answer is settled by asking the remote, as for every other push.
  crate::publish_commit(path, id, target, credentials, pushed).settled(path, credentials)
}
