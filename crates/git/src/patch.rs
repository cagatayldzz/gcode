//! Patches: writing changes or a commit out as text, and reading a patch file to say what it would do before it is applied.

use crate::commit_actions::git;
use git2::{Diff, Patch};
use std::path::{Path, PathBuf};

/// The largest patch file that is read.
pub const LARGEST_PATCH: u64 = 8 * 1024 * 1024;

/// One file a patch touches.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PatchFile {
  /// The path after the patch; a rename reads `old → new`.
  pub path: String,
  pub added: usize,
  pub removed: usize,
  pub binary: bool,
}

/// What a patch holds and whether it fits the working tree.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PatchPreview {
  pub text: String,
  pub files: Vec<PatchFile>,
  /// Why it cannot be applied as it is; `None` when it fits.
  pub problem: Option<String>,
}

/// The bytes a successful command printed, else what Git said.
fn printed(path: &Path, arguments: &[&str]) -> Result<Vec<u8>, String> {
  let output = git(path, arguments)?;
  if output.status.success() {
    Ok(output.stdout)
  } else {
    Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
  }
}

/// The changes of tracked files against HEAD as a patch, binary files included. Untracked files are not part of it.
pub fn changes_patch(path: &Path) -> Result<Vec<u8>, String> {
  let patch = printed(path, &["diff", "--binary", "--no-color", "--no-ext-diff", "HEAD"])?;
  if patch.is_empty() {
    return Err("There are no changes to tracked files.".into());
  }
  Ok(patch)
}

/// One commit as a patch with its message and author, ready for `git am` or applying here.
pub fn commit_patch(path: &Path, commit: &str) -> Result<Vec<u8>, String> {
  let commit = git2::Oid::from_str(commit).map_err(|error| error.message().to_owned())?.to_string();
  printed(path, &["format-patch", "-1", "--stdout", "--binary", "--no-signature", &commit])
}

/// The files of a patch with their line counts.
pub fn patch_files(patch: &[u8]) -> Result<Vec<PatchFile>, String> {
  let message = |error: git2::Error| error.message().to_owned();
  let diff = Diff::from_buffer(patch).map_err(|_| "This file does not hold a patch.".to_owned())?;
  let mut files = Vec::new();
  for (index, delta) in diff.deltas().enumerate() {
    let name = |path: Option<&Path>| path.map(|path| path.to_string_lossy().into_owned()).unwrap_or_default();
    let (old, new) = (name(delta.old_file().path()), name(delta.new_file().path()));
    let shown = match delta.status() {
      git2::Delta::Renamed => format!("{old} → {new}"),
      git2::Delta::Deleted => old,
      _ => new,
    };
    let text = Patch::from_diff(&diff, index).map_err(message)?;
    let (_, added, removed) = text.as_ref().map(|patch| patch.line_stats()).transpose().map_err(message)?.unwrap_or_default();
    files.push(PatchFile { path: shown, added, removed, binary: delta.flags().is_binary() || text.is_none() });
  }
  if files.is_empty() {
    return Err("This file does not hold a patch.".into());
  }
  Ok(files)
}

/// Reads a patch file and checks, without changing anything, whether it applies to the working tree.
pub fn preview_patch(path: &Path, file: &Path) -> Result<PatchPreview, String> {
  let size = std::fs::metadata(file).map_err(|error| format!("Could not read the patch: {error}"))?.len();
  if size > LARGEST_PATCH {
    return Err("This patch is larger than 8 MB.".into());
  }
  let bytes = std::fs::read(file).map_err(|error| format!("Could not read the patch: {error}"))?;
  let files = patch_files(&bytes)?;
  let problem = check(path, file, &["apply", "--check"]).err();
  Ok(PatchPreview { text: String::from_utf8_lossy(&bytes).into_owned(), files, problem })
}

/// Run `git apply` on a file.
fn check(path: &Path, file: &Path, arguments: &[&str]) -> Result<(), String> {
  let file: PathBuf = std::path::absolute(file).map_err(|error| error.to_string())?;
  let name = file.to_str().ok_or("The patch's path is not valid text.")?;
  printed(path, &[arguments, &["--", name]].concat()).map(|_| ())
}

/// Applies a previewed patch to the working tree; nothing is committed or staged. It is refused when the file no longer holds
/// what was previewed, and `git apply` changes nothing unless the whole patch fits.
pub fn apply_patch(path: &Path, file: &Path, previewed: &str) -> Result<(), String> {
  let bytes = std::fs::read(file).map_err(|error| format!("Could not read the patch: {error}"))?;
  if String::from_utf8_lossy(&bytes) != previewed {
    return Err("The patch file changed since the preview. Open it again.".into());
  }
  check(path, file, &["apply"])
}
