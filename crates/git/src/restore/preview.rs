//! What a restore would do, told before it is done, so that a person can agree to exactly that: the files it changes with their
//! patches, and a name of both sides which the restore has to match.

use super::*;
use git2::{ObjectType, Patch};

/// The name of some content: the same for the same bytes, so that what was reviewed can be recognized again.
pub fn content_name(bytes: &[u8]) -> Result<String, String> {
  Oid::hash_object(ObjectType::Blob, bytes).map(|id| id.to_string()).map_err(message)
}

/// One file a restore would change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestorePatch {
  /// Relative to the repository.
  pub path: PathBuf,
  /// From what the file holds now to what the restore gives it.
  pub patch: String,
}

/// What a restore would do at the moment it was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestorePreview {
  pub files: Vec<RestorePatch>,
  /// Names the checkpoint and the present content of every file that would change.
  pub revision: String,
}

/// Reads what [`restore_checkpoint`] of these files would change; nothing is written.
pub fn preview_restore(path: &Path, reference: &str, files: &[PathBuf]) -> Result<RestorePreview, String> {
  let (repository, root) = open(path)?;
  let settled = root.canonicalize().map_err(disk)?;
  let (commit, tree) = tree_at(&repository, reference)?;
  let mut names: Vec<String> = files.iter().filter_map(|file| name_in(&root, &settled, file)).collect();
  names.sort();
  names.dedup();
  let mut seen = commit.to_string().into_bytes();
  let mut changed = Vec::new();
  for name in names {
    let current = read_state(&root, &name)?;
    let entry = tree.get_path(Path::new(&name)).ok();
    // A submodule is not a file of this repository, as in the restore itself.
    if entry.as_ref().is_some_and(|entry| entry.kind() == Some(ObjectType::Commit)) {
      continue;
    }
    let wanted = entry.filter(|entry| entry.kind() == Some(ObjectType::Blob));
    let blob = wanted.as_ref().map(|entry| repository.find_blob(entry.id()).map_err(message)).transpose()?;
    // Compared as the restore compares, so that the preview lists what the restore writes and nothing else.
    let same = match (&current, &wanted) {
      (None, None) => true,
      (Some(state), Some(entry)) if entry.filemode() == i32::from(FileMode::Link) => {
        state.kind == Kind::Link && blob.as_ref().is_some_and(|blob| state.bytes == blob.content())
      }
      (Some(state), Some(entry)) => state.kind != Kind::Link && repository.blob_path(&root.join(&name)).is_ok_and(|id| id == entry.id()),
      _ => false,
    };
    if same {
      continue;
    }
    let before = current.as_ref().map_or(&[][..], |state| state.bytes.as_slice());
    let after = blob.as_ref().map_or(&[][..], |blob| blob.content());
    let at = Path::new(&name);
    let mut patch = Patch::from_buffers(before, Some(at), after, Some(at), None).map_err(message)?;
    let text = String::from_utf8_lossy(&patch.to_buf().map_err(message)?).into_owned();
    // The kind is part of the name: a file turned into a link holds other things than before.
    let present = match &current {
      Some(state) => format!("{:?} {}", state.kind, content_name(&state.bytes)?),
      None => "absent".to_string(),
    };
    seen.extend_from_slice(format!("\0{name}\0{present}").as_bytes());
    changed.push(RestorePatch { path: PathBuf::from(name), patch: text });
  }
  Ok(RestorePreview { files: changed, revision: content_name(&seen)? })
}

/// Restores as [`restore_checkpoint`] does, only while the preview with this `revision` still describes what would happen.
pub fn restore_reviewed(path: &Path, reference: &str, files: &[PathBuf], revision: &str) -> Result<Restored, RestoreFailure> {
  if preview_restore(path, reference, files)?.revision != revision {
    return Err("The files changed since you reviewed them. Look at them again.".to_string().into());
  }
  restore_checkpoint(path, reference, files)
}
