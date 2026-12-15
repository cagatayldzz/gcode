//! Starts, resolves, and finishes a merge in the repository's working tree.

use git2::{IndexEntry, Repository, RepositoryState};
use std::{
  path::Path,
  process::{Command, Output, Stdio},
};

/// A conflicting path and its available index sides.
#[derive(Clone, Debug)]
pub struct MergeFile {
  pub path: String,
  pub conflicts: usize,
  pub ours: bool,
  pub theirs: bool,
  pub can_choose_side: bool,
}

/// The head identities and outstanding files of one in-progress merge.
#[derive(Clone, Debug)]
pub struct MergeState {
  head: git2::Oid,
  incoming: String,
  pub current_branch: String,
  pub files: Vec<MergeFile>,
}

/// Select the current or incoming version of a conflicted file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeSide {
  Current,
  Incoming,
}

/// Report whether starting a merge succeeded or left conflicts to resolve.
#[derive(Debug)]
pub enum MergeOutcome {
  Finished,
  Conflicted(MergeState),
}

fn error(error: git2::Error) -> String {
  error.message().into()
}

fn git(path: &Path, args: &[&str]) -> Result<Output, String> {
  ws_activity::timed(
    "git",
    || crate::describe_git(path, args),
    || {
      let mut command = Command::new("git");
      crate::shell_path::apply(&mut command);
      command
        .arg("-C")
        .arg(path)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("Could not run Git: {error}"))
    },
    crate::describe_output,
  )
}

/// Preserve the Git error text when a merge subcommand fails.
fn checked(output: Output) -> Result<(), String> {
  if output.status.success() {
    return Ok(());
  }
  let stderr = String::from_utf8_lossy(&output.stderr);
  let stdout = String::from_utf8_lossy(&output.stdout);
  let message = stderr.trim();
  // Local changes in the way: name the files and say what to do, instead of git's raw lines ending on "Aborting".
  if let Some(refusal) = crate::overwritten_files_message(&stderr) {
    return Err(refusal);
  }
  Err(if !message.is_empty() {
    message.to_string()
  } else if !stdout.trim().is_empty() {
    stdout.trim().to_string()
  } else {
    format!("Git exited with {}.", output.status)
  })
}

/// Read unresolved paths and their side information from the merge index.
fn merge_files(repository: &Repository, index: &git2::Index) -> Result<Vec<MergeFile>, String> {
  let mut files = std::collections::BTreeMap::new();
  for conflict in index.conflicts().map_err(error)? {
    let conflict = conflict.map_err(error)?;
    let entries = [&conflict.ancestor, &conflict.our, &conflict.their];
    let mut paths: Vec<_> = entries.iter().filter_map(|entry| entry.as_ref().map(|entry| entry.path.as_slice())).collect();
    paths.sort_unstable();
    paths.dedup();
    let same_path = paths.len() == 1;
    let at_path = |entry: &Option<IndexEntry>, path: &[u8]| entry.as_ref().is_some_and(|entry| entry.path == path);
    for path in paths {
      let supported_path = std::str::from_utf8(path).is_ok();
      let name = String::from_utf8_lossy(path).into_owned();
      let conflicts = repository
        .workdir()
        .and_then(|root| {
          let file = root.join(&name);
          let metadata = file.symlink_metadata().ok()?;
          (metadata.is_file() && metadata.len() <= 1024 * 1024).then(|| std::fs::read(file).ok()).flatten()
        })
        .map_or(1, |text| text.split(|byte| *byte == b'\n').filter(|line| line.starts_with(b"<<<<<<< ")).count().max(1));
      files.entry(name.clone()).or_insert_with(|| MergeFile {
        path: name,
        conflicts,
        ours: at_path(&conflict.our, path),
        theirs: at_path(&conflict.their, path),
        can_choose_side: supported_path && same_path && entries.into_iter().filter_map(Option::as_ref).all(|entry| entry.mode != 0o160000),
      });
    }
  }
  Ok(files.into_values().collect())
}

/// Count the conflicts in a prospective merge without updating the working tree.
pub(crate) fn preview(repository: &Repository, head: git2::Oid, other: git2::Oid) -> Result<usize, String> {
  let head = repository.find_commit(head).map_err(error)?;
  let other = repository.find_commit(other).map_err(error)?;
  let index = repository.merge_commits(&head, &other, None).map_err(error)?;
  let mut paths = std::collections::HashSet::new();
  for conflict in index.conflicts().map_err(error)? {
    let conflict = conflict.map_err(error)?;
    paths.extend([conflict.ancestor, conflict.our, conflict.their].into_iter().flatten().map(|entry| entry.path));
  }
  Ok(paths.len())
}

/// Read Git's merge metadata and conflicts into the state shown by the merge view.
pub fn read_merge(path: &Path) -> Result<MergeState, String> {
  let repository = Repository::discover(path).map_err(error)?;
  if repository.state() != RepositoryState::Merge {
    return Err("There is no merge in progress.".into());
  }
  let head = repository.head().map_err(error)?;
  let incoming = std::fs::read_to_string(repository.path().join("MERGE_HEAD")).map_err(|error| error.to_string())?;
  let files = merge_files(&repository, &repository.index().map_err(error)?)?;
  let current_branch = head.shorthand().unwrap_or("HEAD").into();
  let head = head.peel_to_commit().map_err(error)?.id();
  Ok(MergeState { head, incoming, current_branch, files })
}

/// Begin merging the chosen branch after confirming the current branch still matches.
pub fn start_merge(path: &Path, branch: &str, current_branch: &str) -> Result<MergeOutcome, String> {
  if branch.starts_with('-') || branch.trim().is_empty() {
    return Err("Select a branch to merge.".into());
  }
  let repository = Repository::discover(path).map_err(error)?;
  if repository.state() != RepositoryState::Clean || repository.head().map_err(error)?.shorthand().ok() != Some(current_branch) {
    return Err("The repository or current branch changed. Refresh before merging.".into());
  }
  // Uncommitted changes are fine: git itself refuses, and changes nothing, when the merge would overwrite them.
  let output = git(path, &["merge", "--no-ff", "--no-edit", "--", branch])?;
  if output.status.success() {
    return Ok(MergeOutcome::Finished);
  }
  if repository.state() == RepositoryState::Merge {
    return read_merge(path).map(MergeOutcome::Conflicted);
  }
  checked(output)?;
  Ok(MergeOutcome::Finished)
}

/// Merges over uncommitted changes: they are set aside in the branch's stash first. A merge that finishes puts them back; with conflicts,
/// or when the merge fails, they stay in the stash (a failed merge changes nothing, so they are put back at once) and the caller says so.
pub fn start_merge_over_local_changes(path: &Path, branch: &str, current_branch: &str) -> Result<MergeOutcome, String> {
  crate::stash_changes(path, current_branch)?;
  match start_merge(path, branch, current_branch) {
    // The merge is done: bring the changes back. If they cannot be restored they remain in the stash.
    Ok(MergeOutcome::Finished) => match crate::restore_stash(path, current_branch) {
      Ok(()) => {
        let _ = crate::discard_stash(path, current_branch);
        Ok(MergeOutcome::Finished)
      }
      Err(error) => Err(format!("The merge finished, but your changes could not be put back. They are kept in this branch's stash: {error}")),
    },
    // The conflicts are resolved first; the changes wait in the stash meanwhile.
    Ok(conflicted) => Ok(conflicted),
    Err(error) => match crate::restore_stash(path, current_branch) {
      Ok(()) => {
        let _ = crate::discard_stash(path, current_branch);
        Err(error)
      }
      Err(restore) => Err(format!("{error} Your changes are kept in this branch's stash: {restore}")),
    },
  }
}

impl MergeState {
  /// Compare the endpoints so an earlier dialog cannot act on a different merge.
  pub fn same_merge(&self, other: &Self) -> bool {
    (self.head, &self.incoming, &self.current_branch) == (other.head, &other.incoming, &other.current_branch)
  }

  /// Read the latest conflict state while verifying the merge identity.
  pub fn refresh(&self, path: &Path) -> Result<Self, String> {
    let current = read_merge(path)?;
    if !self.same_merge(&current) {
      return Err("The merge in this repository changed. Reopen the conflict resolver.".into());
    }
    Ok(current)
  }

  /// Stage the chosen side for a conflict, then reload the remaining conflicts.
  pub fn resolve(&self, path: &Path, file: &str, side: MergeSide) -> Result<Self, String> {
    let current = self.refresh(path)?;
    let item = current
      .files
      .iter()
      .find(|item| item.path == file && item.can_choose_side)
      .ok_or("This file no longer has a conflict that can be resolved by choosing a side.")?;
    let exists = if side == MergeSide::Current { item.ours } else { item.theirs };
    let workdir = super::workdir_file(path, Path::new("")).ok_or("Could not find the repository working directory.")?;
    if exists {
      let flag = if side == MergeSide::Current { "--ours" } else { "--theirs" };
      checked(git(&workdir, &["checkout", flag, "--", file])?)?;
      checked(git(&workdir, &["add", "--", file])?)?;
    } else {
      checked(git(&workdir, &["rm", "-f", "--", file])?)?;
    }
    self.refresh(path)
  }

  /// Restore the conflict for a file from the recorded merge sides.
  pub fn undo(&self, path: &Path, file: &str) -> Result<Self, String> {
    self.refresh(path)?;
    let workdir = super::workdir_file(path, Path::new("")).ok_or("Could not find the repository working directory.")?;
    let undo = git(&workdir, &["ls-files", "--resolve-undo", "--", file])?;
    if undo.stdout.is_empty() {
      return Err("Git no longer has a conflict resolution to undo for this file.".into());
    }
    if !git(&workdir, &["diff", "--quiet", "--", file])?.status.success() {
      return Err("Save or set aside unstaged edits to this file before undoing its resolution.".into());
    }
    checked(git(&workdir, &["checkout", "-m", "--", file])?)?;
    self.refresh(path)
  }

  /// Continue or abort only the merge represented by this state.
  pub fn finish(&self, path: &Path, abort: bool) -> Result<(), String> {
    let current = self.refresh(path)?;
    if !abort && !current.files.is_empty() {
      return Err("Resolve and stage every conflicted file before continuing.".into());
    }
    checked(git(path, &["merge", if abort { "--abort" } else { "--continue" }])?)
  }
}

/// What happened to a conflicted file on each side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictKind {
  /// Both sides changed it.
  BothModified,
  /// Both sides added a file at this path.
  AddedByBoth,
  /// This branch deleted it, the other changed it.
  DeletedByUs,
  /// The other branch deleted it, this one changed it.
  DeletedByThem,
  /// Both sides deleted it.
  DeletedByBoth,
}

/// The three versions of a conflicted file, from the index: the common ancestor, this branch's and the other branch's. A side that
/// does not have the file is `None`. A file that is not text has no text: `binary` says so, and the versions stay `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictVersions {
  pub kind: ConflictKind,
  pub base: Option<String>,
  pub ours: Option<String>,
  pub theirs: Option<String>,
  pub binary: bool,
}

/// Reads the base, ours and theirs versions of a conflicted file of the merge in progress.
pub fn conflict_versions(path: &Path, file: &str) -> Result<ConflictVersions, String> {
  let repository = Repository::discover(path).map_err(error)?;
  let index = repository.index().map_err(error)?;
  let conflicts = index.conflicts().map_err(error)?;
  for conflict in conflicts {
    let conflict = conflict.map_err(error)?;
    let named = [&conflict.ancestor, &conflict.our, &conflict.their]
      .into_iter()
      .flatten()
      .any(|entry| std::str::from_utf8(&entry.path).is_ok_and(|entry| entry == file));
    if !named {
      continue;
    }
    let kind = match (&conflict.ancestor, &conflict.our, &conflict.their) {
      (None, Some(_), Some(_)) => ConflictKind::AddedByBoth,
      (Some(_), None, Some(_)) => ConflictKind::DeletedByUs,
      (Some(_), Some(_), None) => ConflictKind::DeletedByThem,
      (_, None, None) => ConflictKind::DeletedByBoth,
      _ => ConflictKind::BothModified,
    };
    let mut binary = false;
    let mut read = |entry: &Option<IndexEntry>| -> Result<Option<String>, String> {
      let Some(entry) = entry else { return Ok(None) };
      let blob = repository.find_blob(entry.id).map_err(error)?;
      match std::str::from_utf8(blob.content()) {
        Ok(text) if !blob.is_binary() => Ok(Some(text.to_owned())),
        _ => {
          binary = true;
          Ok(None)
        }
      }
    };
    let (base, ours, theirs) = (read(&conflict.ancestor)?, read(&conflict.our)?, read(&conflict.their)?);
    return Ok(ConflictVersions { kind, base, ours, theirs, binary });
  }
  Err(format!("{file} has no conflict in this merge."))
}

/// How many conflict blocks a file still has. A file with a marker that does not belong to a complete block counts it too, so a
/// half-edited file is not mistaken for a resolved one.
pub fn unresolved_conflicts(text: &str) -> usize {
  let complete = crate::conflict_markers::conflict_regions(text).len();
  let openings = text.lines().filter(|line| line.starts_with("<<<<<<<")).count();
  complete.max(openings)
}
