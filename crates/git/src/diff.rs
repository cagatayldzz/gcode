//! Patches and file versions of the working tree.

use crate::*;
use git2::{DiffFormat, DiffOptions, Repository};
use std::path::{Path, PathBuf};

/// The unified diff of one file against the last commit (staged and unstaged changes together, untracked
/// files as new), with the whole file as context. `file` is relative to the repository.
pub fn file_diff(path: &Path, file: &Path) -> Result<String, String> {
  working_tree_patch(path, Some(file), None, None)
}

/// [`file_diff`] of a renamed file: `from` is where it was before, so the patch shows what changed inside it instead of a deleted
/// file and a new one.
pub fn renamed_file_diff(path: &Path, file: &Path, from: &Path) -> Result<String, String> {
  working_tree_patch(path, Some(file), Some(from), None)
}

/// Every staged and unstaged change against HEAD, including untracked files.
pub fn all_changes_diff(path: &Path) -> Result<String, String> {
  working_tree_patch(path, None, None, None)
}

/// The net changes on disk since a fixed starting commit, including committed and untracked files.
pub fn changes_since(path: &Path, base: &str) -> Result<String, String> {
  let id = git2::Oid::from_str(base).map_err(|error| error.to_string())?;
  working_tree_patch(path, None, None, Some(id))
}

/// Context lines that cover any file: a diff of one file carries the whole file, so that the interface can expand the unchanged lines
/// between and around the changes (it collapses them to a few lines at first).
pub(crate) const WHOLE_FILE: u32 = u32::MAX;

/// Build a patch against the requested baseline, optionally limited to a file or rename.
pub(crate) fn working_tree_patch(path: &Path, file: Option<&Path>, from: Option<&Path>, base: Option<git2::Oid>) -> Result<String, String> {
  let repository = Repository::discover(path).map_err(|error| error.message().to_string())?;
  let head = match base {
    Some(id) => Some(repository.find_commit(id).and_then(|commit| commit.tree()).map_err(|error| error.to_string())?),
    None => repository.head().ok().and_then(|head| head.peel_to_tree().ok()),
  };
  let mut options = DiffOptions::new();
  options.include_untracked(true).show_untracked_content(true).recurse_untracked_dirs(true);
  if let Some(file) = file {
    // `pathspec` can fail in libgit2 0.22 (a path with a NUL byte); such a file then shows no diff.
    if options.pathspec(file).is_ok() {
      options.context_lines(WHOLE_FILE);
    }
  }
  if let Some(from) = from {
    // A path libgit2 refuses (one with a NUL byte) matches nothing, so the result is ignored.
    let _ = options.pathspec(from);
  }
  // With conflicts in the index, the index-aware diff has no content for a conflicted file; against the files on disk it shows the
  // conflict markers as added lines, which is what the user has to resolve.
  let conflicted = repository.index().is_ok_and(|index| index.has_conflicts());
  let mut diff = if conflicted {
    repository.diff_tree_to_workdir(head.as_ref(), Some(&mut options))
  } else {
    repository.diff_tree_to_workdir_with_index(head.as_ref(), Some(&mut options))
  }
  .map_err(|error| error.message().to_string())?;
  if from.is_some() || base.is_some() {
    diff.find_similar(Some(git2::DiffFindOptions::new().renames(true).for_untracked(true))).map_err(|error| error.message().to_string())?;
  }
  patch_text(&diff)
}

/// A diff as the text of a unified patch.
pub(crate) fn patch_text(diff: &git2::Diff) -> Result<String, String> {
  let mut patch = String::new();
  diff
    .print(DiffFormat::Patch, |_, _, line| {
      if matches!(line.origin(), '+' | '-' | ' ') {
        patch.push(line.origin());
      }
      patch.push_str(&String::from_utf8_lossy(line.content()));
      true
    })
    .map_err(|error| error.message().to_string())?;
  Ok(patch)
}

/// The absolute path of a file given relative to the repository containing `path`.
pub fn workdir_file(path: &Path, file: &Path) -> Option<PathBuf> {
  Repository::discover(path).ok()?.workdir().map(|workdir| workdir.join(file))
}

/// File contents in HEAD and the working tree, bounded per version for previews.
pub struct FileVersions {
  pub original: Option<Vec<u8>>,
  pub current: Option<Vec<u8>>,
}

/// Reads regular files relative to the repository root. Missing versions are returned as `None`.
pub fn file_versions(path: &Path, file: &Path, limit: usize) -> Result<FileVersions, String> {
  file_versions_with_original(path, file, file, limit)
}

/// Reads preview versions of a file whose path may have changed since HEAD.
pub fn file_versions_with_original(path: &Path, file: &Path, original_file: &Path, limit: usize) -> Result<FileVersions, String> {
  use std::{fs, io::Read};

  let repository = Repository::discover(path).map_err(|error| error.to_string())?;
  let workdir = repository.workdir().ok_or("The repository has no working folder.")?;
  let head = repository.head().ok().and_then(|head| head.peel_to_tree().ok());
  let original = head.as_ref().and_then(|tree| tree.get_path(original_file).ok()).filter(|entry| matches!(entry.filemode(), 0o100644 | 0o100755));
  let original = original
    .map(|entry| -> Result<_, String> {
      let odb = repository.odb().map_err(|error| error.to_string())?;
      let (size, _) = odb.read_header(entry.id()).map_err(|error| error.to_string())?;
      if size > limit {
        return Err("The original file is too large to preview.".into());
      }
      let blob = repository.find_blob(entry.id()).map_err(|error| error.to_string())?;
      Ok(blob.content().to_vec())
    })
    .transpose()?;

  let current_path = commit::confined(workdir, file)?;
  let current = match fs::symlink_metadata(&current_path) {
    Ok(metadata) if metadata.is_file() => {
      let mut bytes = Vec::new();
      fs::File::open(current_path).and_then(|file| file.take(limit as u64 + 1).read_to_end(&mut bytes)).map_err(|error| error.to_string())?;
      if bytes.len() > limit {
        return Err("The current file is too large to preview.".into());
      }
      Some(bytes)
    }
    Ok(_) => None,
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
    Err(error) => return Err(error.to_string()),
  };
  Ok(FileVersions { original, current })
}

/// The unified diff of several files against the last commit, in one pass over the repository (one pass per file would scan
/// the whole working tree every time, which takes minutes for a thousand files). `files` are relative to the repository and
/// match literally, so a path such as `app/[id]/page.tsx` is not read as a pattern.
pub fn diff_files(path: &Path, files: &[PathBuf]) -> Result<String, String> {
  if files.is_empty() {
    return Ok(String::new());
  }
  let repository = Repository::discover(path).map_err(|error| error.message().to_string())?;
  let head = repository.head().ok().and_then(|head| head.peel_to_tree().ok());
  let mut options = DiffOptions::new();
  options.include_untracked(true).show_untracked_content(true).recurse_untracked_dirs(true).disable_pathspec_match(true);
  for file in files {
    // A path libgit2 refuses (one with a NUL byte) matches nothing, so the result is ignored.
    let _ = options.pathspec(file);
  }
  let diff = repository.diff_tree_to_workdir_with_index(head.as_ref(), Some(&mut options)).map_err(|error| error.message().to_string())?;
  patch_text(&diff)
}
