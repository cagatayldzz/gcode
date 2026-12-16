//! Every stash of a repository, whoever made it: what it holds, applying it while keeping it, and dropping it. A stash is named
//! by its commit id, so a list that went out of date can never make an operation hit another entry.

use crate::commit_actions::git;
use git2::Repository;
use std::{path::Path, process::Output};

/// The longest stash diff that is shown, in bytes.
pub const LARGEST_STASH_PATCH: usize = 256 * 1024;

/// One entry of the stash.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StashEntry {
  /// The commit that holds it.
  pub id: String,
  /// Git's name for its current place, `stash@{0}` for the newest.
  pub selector: String,
  pub subject: String,
  /// When it was made, in seconds since 1970.
  pub time: i64,
}

/// The text of a successful command, else what Git said.
fn text(output: Output) -> Result<String, String> {
  if output.status.success() {
    return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
  }
  let error = String::from_utf8_lossy(&output.stderr);
  let error = if error.trim().is_empty() { String::from_utf8_lossy(&output.stdout) } else { error };
  Err(if error.trim().is_empty() { format!("git exited with {}.", output.status) } else { error.trim().to_owned() })
}

/// The stash entries, newest first.
pub fn stashes(path: &Path) -> Result<Vec<StashEntry>, String> {
  let listing = text(git(path, &["stash", "list", "--format=%H%x09%gd%x09%ct%x09%gs"])?)?;
  Ok(
    listing
      .lines()
      .filter_map(|line| {
        let mut fields = line.splitn(4, '\t');
        let (id, selector, time) = (fields.next()?, fields.next()?, fields.next()?.parse().ok()?);
        Some(StashEntry { id: id.into(), selector: selector.into(), time, subject: fields.next()?.into() })
      })
      .collect(),
  )
}

/// The entry with this id as it stands now.
fn find(path: &Path, id: &str) -> Result<StashEntry, String> {
  stashes(path)?.into_iter().find(|entry| entry.id == id).ok_or_else(|| "That stash is no longer there. Open the list again.".into())
}

/// What a stash would change, untracked files included, as a patch cut at [`LARGEST_STASH_PATCH`].
pub fn stash_patch(path: &Path, id: &str) -> Result<String, String> {
  let entry = find(path, id)?;
  let mut patch = text(git(path, &["stash", "show", "--patch", "--stat", "--include-untracked", "--no-color", &entry.id])?)?;
  if patch.len() > LARGEST_STASH_PATCH {
    let mut end = LARGEST_STASH_PATCH;
    while !patch.is_char_boundary(end) {
      end -= 1;
    }
    patch.truncate(end);
    patch.push_str("\n… the rest is not shown.\n");
  }
  Ok(patch)
}

/// Puts a stash's changes into the working tree and keeps the entry, so nothing can be lost. It is refused while another Git
/// operation is unfinished; Git itself refuses to overwrite local changes, and conflicts are left marked in the files.
pub fn apply_stash(path: &Path, id: &str) -> Result<(), String> {
  let entry = find(path, id)?;
  let repository = Repository::discover(path).map_err(|error| error.message().to_owned())?;
  crate::operation::require_idle(&repository)?;
  text(git(path, &["stash", "apply", &entry.id])?)
    .map(|_| ())
    .map_err(|error| format!("The stash is kept. Review the working tree before trying again. {error}"))
}

/// Removes a stash entry for good.
pub fn drop_stash(path: &Path, id: &str) -> Result<(), String> {
  let entry = find(path, id)?;
  text(git(path, &["stash", "drop", &entry.selector])?).map(|_| ())
}
