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
