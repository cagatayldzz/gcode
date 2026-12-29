//! Workspace edits returned by a language server (rename, and other refactorings): read safely, then applied to texts so they can be
//! previewed before anything is written.

use crate::{apply_text_edits, file_path};
use lsp_types::TextEdit;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The edits one file receives.
#[derive(Clone, Debug, PartialEq)]
pub struct FileEdits {
  pub path: PathBuf,
  pub edits: Vec<TextEdit>,
}

/// One file as it would look after the edits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
  pub path: PathBuf,
  pub before: String,
  pub after: String,
  /// How many edits it receives.
  pub count: usize,
}

/// Reads a `WorkspaceEdit`. Only text edits are accepted, and only inside `root`: a server that asks to create, rename or delete a
/// file, or to write somewhere else, is refused as a whole, so a refactoring never half-applies.
pub fn parse_workspace_edit(value: &Value, root: &Path) -> Result<Vec<FileEdits>, String> {
  let mut files: Vec<FileEdits> = Vec::new();
  let mut add = |uri: &str, edits: &Value| -> Result<(), String> {
    let path = file_path(uri).ok_or_else(|| format!("The language server named something that is not a file: {uri}"))?;
    if !path.starts_with(root) {
      return Err(format!("The language server asked to change a file outside the project: {}", path.display()));
    }
    let parsed: Vec<TextEdit> =
      serde_json::from_value(edits.clone()).map_err(|error| format!("The language server sent an edit that cannot be read: {error}"))?;
    match files.iter_mut().find(|known| known.path == path) {
      Some(known) => known.edits.extend(parsed),
      None => files.push(FileEdits { path, edits: parsed }),
    }
    Ok(())
  };
  if let Some(changes) = value.get("changes").and_then(Value::as_object) {
    for (uri, edits) in changes {
      add(uri, edits)?;
    }
  }
  for change in value.get("documentChanges").and_then(Value::as_array).into_iter().flatten() {
    if change.get("kind").is_some() {
      return Err("The language server asked to create, rename or delete a file, which is not done from here.".into());
    }
    let uri = change["textDocument"]["uri"].as_str().ok_or("The language server sent an edit without a file.")?;
    add(uri, &change["edits"])?;
  }
  files.retain(|file| !file.edits.is_empty());
  Ok(files)
}

/// Applies the edits to the current text of each file (`read` gives it) without writing anything. One file that cannot be read or
/// whose edits do not fit fails the whole preview.
pub fn preview(files: &[FileEdits], read: impl Fn(&Path) -> Option<String>) -> Result<Vec<Preview>, String> {
  files
    .iter()
    .map(|file| {
      let before = read(&file.path).ok_or_else(|| format!("Could not read {}.", file.path.display()))?;
      let after = apply_text_edits(&before, &file.edits).map_err(|error| format!("{}: {error}", file.path.display()))?;
      Ok(Preview { path: file.path.clone(), before, after, count: file.edits.len() })
    })
    .collect()
}

/// The first file of a preview whose text is no longer the one the preview was made from, or cannot be read any more. A rename is
/// applied only when there is none, so that an answer to old text never overwrites newer work.
pub fn stale_file(previews: &[Preview], current: impl Fn(&Path) -> Option<String>) -> Option<&Path> {
  previews.iter().find(|preview| current(&preview.path).as_deref() != Some(preview.before.as_str())).map(|preview| preview.path.as_path())
}

/// What writing the files of a rename needs from the file system. The program uses [`StdDisk`]; a test stands in a double that fails at
/// a chosen step.
pub trait Disk {
  /// Writes `text` to a new file beside `target` with the permissions of `target`, and returns its path. Fails, without changing
  /// `target`, when `target` cannot be replaced (read-only, no room, gone).
  fn stage(&self, target: &Path, text: &str) -> std::io::Result<PathBuf>;

  /// Puts the staged file in the place of `target` in one step.
  fn replace(&self, staged: &Path, target: &Path) -> std::io::Result<()>;

  /// Deletes a staged file that is not needed. A failure is not worth reporting: it leaves only an unused file.
  fn discard(&self, staged: &Path);
}

/// The real file system: staged files are siblings of their target, so that replacing is a rename inside one folder.
pub struct StdDisk;

impl Disk for StdDisk {
  /// Writes the staged sibling after checking that the target can be replaced at all.
  fn stage(&self, target: &Path, text: &str) -> std::io::Result<PathBuf> {
    let metadata = std::fs::metadata(target)?;
    // A rename would replace a read-only file without complaint, which a direct write never did: keep refusing it.
    if metadata.permissions().readonly() {
      return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "the file is read-only"));
    }
    let name = target.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let staged = target.with_file_name(format!(".{name}.rename-{}.tmp", std::process::id()));
    let written = std::fs::write(&staged, text).and_then(|()| std::fs::set_permissions(&staged, metadata.permissions()));
    if let Err(error) = written {
      let _ = std::fs::remove_file(&staged);
      return Err(error);
    }
    Ok(staged)
  }

  /// Renames the staged file over the target.
  fn replace(&self, staged: &Path, target: &Path) -> std::io::Result<()> {
    std::fs::rename(staged, target)
  }

  /// Removes the staged file, if it is still there.
  fn discard(&self, staged: &Path) {
    let _ = std::fs::remove_file(staged);
  }
}

/// Writes the `after` text of every preview, all or none. Every file is staged first, so a file that cannot be written (read-only,
/// disk full, a vanished folder) is found before any file has changed. The staged files then replace the originals one by one; if
/// one replacement fails, the files already replaced get their `before` text back. The error says what happened and, when a file could
/// not be restored, which ones are left with the new text.
pub fn write_files(previews: &[&Preview], disk: &dyn Disk) -> Result<(), String> {
  // Stage everything; the first failure discards what was staged and nothing has changed.
  let mut staged: Vec<PathBuf> = Vec::with_capacity(previews.len());
  for preview in previews {
    match disk.stage(&preview.path, &preview.after) {
      Ok(path) => staged.push(path),
      Err(error) => {
        staged.iter().for_each(|path| disk.discard(path));
        return Err(format!("Could not write {}: {error}. No file was changed.", preview.path.display()));
      }
    }
  }
  for (index, preview) in previews.iter().enumerate() {
    let Err(error) = disk.replace(&staged[index], &preview.path) else { continue };
    // Put the original text back in every file that was already replaced, and drop the staged files that were never used.
    staged[index..].iter().for_each(|path| disk.discard(path));
    let mut unrestored = Vec::new();
    for done in previews[..index].iter().rev() {
      let restored = disk.stage(&done.path, &done.before).and_then(|path| {
        let replaced = disk.replace(&path, &done.path);
        if replaced.is_err() {
          disk.discard(&path);
        }
        replaced
      });
      if restored.is_err() {
        unrestored.push(done.path.display().to_string());
      }
    }
    let failed = format!("Could not write {}: {error}.", preview.path.display());
    return Err(if unrestored.is_empty() {
      format!("{failed} The files already written were restored, so nothing changed.")
    } else {
      format!(
        "{failed} These files could not be restored and hold the renamed text: {}. Restore them from local history or version control.",
        unrestored.join(", ")
      )
    });
  }
  Ok(())
}

/// Writes a preview to files that are only on disk: nothing when one of them changed since the preview, else all or none.
pub fn write_unchanged(previews: &[Preview]) -> Result<(), String> {
  if let Some(path) = stale_file(previews, |path| std::fs::read_to_string(path).ok()) {
    return Err(format!("{} changed after the preview, so no file was written.", path.display()));
  }
  write_files(&previews.iter().collect::<Vec<_>>(), &StdDisk)
}

/// Gives files written by [`write_unchanged`] their earlier text back, for when the rest of a refactoring cannot be applied. A
/// file that changed again in the meantime is newer work, so then nothing is restored and the error says which file it is.
pub fn restore_written(previews: &[Preview]) -> Result<(), String> {
  let reversed: Vec<Preview> =
    previews.iter().map(|preview| Preview { before: preview.after.clone(), after: preview.before.clone(), ..preview.clone() }).collect();
  write_unchanged(&reversed)
}
