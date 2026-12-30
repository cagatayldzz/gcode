//! What someone away from the desktop needs to finish a stopped merge, rebase, cherry-pick or revert: the state of the operation
//! with an identity, the working text of a conflicted file, resolving it, and the files a merge would conflict in.

use crate::{conflict_versions, MergeSide, Operation};
use git2::{Index, ObjectType, Oid, Repository};
use std::{
  collections::BTreeMap,
  path::{Path, PathBuf},
};

/// One path that still has a conflict in the index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictEntry {
  pub path: String,
  /// Whether this branch's side (stage two) has the file.
  pub ours: bool,
  /// Whether the other side (stage three) has the file.
  pub theirs: bool,
}

/// The operation that is under way, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationState {
  pub operation: Operation,
  /// The branch being worked on, also while a rebase has detached `HEAD`.
  pub branch: String,
  /// Changes whenever the operation moves on or is replaced, so that an old view cannot act on a newer one.
  pub token: String,
  pub files: Vec<ConflictEntry>,
}

/// A conflicted file as it is in the working tree now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkingFile {
  /// Absent when the file does not exist, is not a regular file or is longer than the limit asked for.
  pub bytes: Option<Vec<u8>>,
  /// Changes when the working file or one of the index sides does.
  pub revision: String,
}

// The words of a libgit2 failure.
fn message(error: git2::Error) -> String {
  error.message().to_string()
}

// Every conflicted path with the sides that have it.
fn conflicts(index: &Index) -> Result<Vec<ConflictEntry>, String> {
  let mut found: BTreeMap<String, ConflictEntry> = BTreeMap::new();
  for conflict in index.conflicts().map_err(message)? {
    let conflict = conflict.map_err(message)?;
    for (side, entry) in [conflict.ancestor, conflict.our, conflict.their].into_iter().enumerate() {
      let Some(entry) = entry else { continue };
      // A name that is not UTF-8 cannot be named back by the phone; it is resolved at the computer.
      let Ok(path) = String::from_utf8(entry.path) else { continue };
      let item = found.entry(path.clone()).or_insert(ConflictEntry { path, ours: false, theirs: false });
      item.ours |= side == 1;
      item.theirs |= side == 2;
    }
  }
  Ok(found.into_values().collect())
}

/// Reads the operation in progress with the conflicts that are left.
pub fn operation_state(path: &Path) -> Result<OperationState, String> {
  let repository = Repository::discover(path).map_err(message)?;
  let operation = Operation::read(&repository);
  let read = |name: &str| std::fs::read_to_string(repository.path().join(name)).unwrap_or_default().trim().to_string();
  let head = repository.head().ok();
  let id = head.as_ref().and_then(|head| head.peel_to_commit().ok()).map(|commit| commit.id().to_string()).unwrap_or_default();
  // A rebase detaches HEAD and keeps the branch's name aside.
  let rebased = [read("rebase-merge/head-name"), read("rebase-apply/head-name")].into_iter().find(|name| !name.is_empty());
  let branch = match rebased {
    Some(name) => name.strip_prefix("refs/heads/").unwrap_or(&name).to_string(),
    None => head
      .as_ref()
      .and_then(|head| head.shorthand().ok().map(str::to_string))
      .or_else(|| repository.find_reference("HEAD").ok()?.symbolic_target().ok()??.strip_prefix("refs/heads/").map(str::to_string))
      .unwrap_or_default(),
  };
  let marks =
    ["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "REBASE_HEAD", "ORIG_HEAD", "rebase-merge/msgnum", "rebase-merge/done", "rebase-apply/next"];
  let identity = format!("{operation:?}\n{id}\n{branch}\n{}", marks.map(read).join("\n"));
  let token = Oid::hash_object(ObjectType::Blob, identity.as_bytes()).map_err(message)?.to_string();
  let files = conflicts(&repository.index().map_err(message)?)?;
  Ok(OperationState { operation, branch, token, files })
}

/// The repository's folder and the place of a conflicted `file` in it. Only a path the index holds a conflict for is taken, and
/// none of its folders may lead out of the working tree through a link.
fn conflicted_path(repository: &Repository, file: &str) -> Result<(PathBuf, PathBuf), String> {
  if !conflicts(&repository.index().map_err(message)?)?.iter().any(|entry| entry.path == file) {
    return Err(format!("{file} has no conflict any more."));
  }
  let workdir = repository.workdir().ok_or("The repository has no working tree.")?;
  let workdir = workdir.canonicalize().map_err(|error| error.to_string())?;
  let target = workdir.join(file);
  // The nearest folder that exists decides where a file written here would end up.
  let existing = target.ancestors().skip(1).find(|folder| folder.symlink_metadata().is_ok()).ok_or("The file has no folder.")?;
  if !existing.canonicalize().map_err(|error| error.to_string())?.starts_with(&workdir) {
    return Err(format!("{file} leads outside the repository. Resolve it on the computer."));
  }
  Ok((workdir, target))
}

/// The working copy of a conflicted file, read when it is a regular file of at most `limit` bytes.
pub fn conflict_working_file(path: &Path, file: &str, limit: usize) -> Result<WorkingFile, String> {
  let repository = Repository::discover(path).map_err(message)?;
  let (_, target) = conflicted_path(&repository, file)?;
  let metadata = target.symlink_metadata().ok();
  let content = match &metadata {
    Some(metadata) if metadata.is_file() => Some(std::fs::read(&target).map_err(|error| error.to_string())?),
    _ => None,
  };
  let versions = conflict_versions(path, file)?;
  let mut identity = content.clone().unwrap_or_default();
  identity.extend_from_slice(format!("\0{}\0{versions:?}", metadata.is_some()).as_bytes());
  let revision = Oid::hash_object(ObjectType::Blob, &identity).map_err(message)?.to_string();
  Ok(WorkingFile { bytes: content.filter(|bytes| bytes.len() <= limit), revision })
}

// Runs one Git command in the working tree, with the file named literally.
fn run(workdir: &Path, arguments: &[&str]) -> Result<(), String> {
  let arguments: Vec<&str> = std::iter::once("--literal-pathspecs").chain(arguments.iter().copied()).collect();
  let output = crate::commit_actions::git(workdir, &arguments)?;
  if output.status.success() {
    Ok(())
  } else {
    Err(crate::commit_actions::failure(&output, "Git could not resolve the file."))
  }
}

/// Writes `text` as the result of a conflicted file and stages it. A file with Windows line endings keeps them. Text that still
/// holds a conflict block is refused.
pub fn resolve_with_text(path: &Path, file: &str, text: &str) -> Result<(), String> {
  if crate::unresolved_conflicts(text) > 0 {
    return Err("The result still has conflict markers.".into());
  }
  let repository = Repository::discover(path).map_err(message)?;
  let (workdir, target) = conflicted_path(&repository, file)?;
  if target.symlink_metadata().is_ok_and(|metadata| !metadata.is_file()) {
    return Err(format!("{file} is not a text file. Choose one side."));
  }
  let windows = std::fs::read(&target).is_ok_and(|bytes| bytes.windows(2).any(|pair| pair == b"\r\n"));
  let unix = text.replace("\r\n", "\n");
  let content = if windows { unix.replace('\n', "\r\n") } else { unix };
  if let Some(folder) = target.parent() {
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
  }
  std::fs::write(&target, content).map_err(|error| error.to_string())?;
  run(&workdir, &["add", "--", file])
}

/// Takes one side of a conflicted file as its result. A side that deleted the file deletes it.
pub fn resolve_with_side(path: &Path, file: &str, side: MergeSide) -> Result<(), String> {
  let repository = Repository::discover(path).map_err(message)?;
  let (workdir, _) = conflicted_path(&repository, file)?;
  let entry = conflicts(&repository.index().map_err(message)?)?.into_iter().find(|entry| entry.path == file);
  let entry = entry.ok_or_else(|| format!("{file} has no conflict any more."))?;
  let exists = if side == MergeSide::Current { entry.ours } else { entry.theirs };
  if !exists {
    return run(&workdir, &["rm", "-f", "--", file]);
  }
  let flag = if side == MergeSide::Current { "--ours" } else { "--theirs" };
  run(&workdir, &["checkout", flag, "--", file])?;
  run(&workdir, &["add", "--", file])
}

/// The files a merge of `branch` into the current commit would conflict in. Nothing in the working tree is touched.
pub fn predicted_conflicts(path: &Path, branch: &str) -> Result<Vec<String>, String> {
  let repository = Repository::discover(path).map_err(message)?;
  let head = repository.head().map_err(message)?.peel_to_commit().map_err(message)?;
  let other = repository.revparse_single(branch).map_err(message)?.peel_to_commit().map_err(message)?;
  let index = repository.merge_commits(&head, &other, None).map_err(message)?;
  Ok(conflicts(&index)?.into_iter().map(|entry| entry.path).collect())
}

/// The commit a revision, such as a branch name, stands for.
pub fn commit_id(path: &Path, revision: &str) -> Option<String> {
  let repository = Repository::discover(path).ok()?;
  let commit = repository.revparse_single(revision).ok()?.peel_to_commit().ok()?;
  Some(commit.id().to_string())
}
