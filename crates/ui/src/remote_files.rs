//! A paired phone's changes to the files of a project: making, moving and deleting entries, and replacing text across them. The
//! files the desktop holds unsaved text of are noted on the interface thread; everything else happens off it.

use crate::explorer::{move_file, trash_file};
use crate::host;
use crate::remote_views::Job;
use crate::strings::{tr, trf};
use gpui_kit::*;
use std::path::{Path, PathBuf};
use ws_remote::{ChangeError, Method};

/// The words for why an entry was not changed.
fn words(error: ChangeError) -> String {
  match error {
    ChangeError::Missing => tr("remoteNoFile").to_string(),
    ChangeError::Exists => tr("remoteNameTaken").to_string(),
    ChangeError::Inside => tr("fileActionsFolderMovedFailed").to_string(),
    ChangeError::Changed => tr("remoteEntryChanged").to_string(),
    ChangeError::Failed(error) => trf("fileActionsFileOperationFailed", &[&error]),
  }
}

/// Whether unsaved text belongs to the entry at `path` or to something below it.
fn holds(unsaved: &[PathBuf], path: &Path) -> bool {
  let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
  let path = real(path);
  unsaved.iter().any(|open| real(open).starts_with(&path))
}

/// The work for one of these requests in the folder `root`.
pub(crate) fn job(method: Method, root: PathBuf, cx: &App) -> Job {
  let unsaved: Vec<PathBuf> = host::windows(cx).into_iter().flat_map(|(_, workspace)| workspace.read(cx).remote_unsaved(cx)).collect();
  Box::new(move || match method {
    Method::PlanChange { change, .. } => ws_remote::plan_change(&root, &change).map_err(words),
    Method::ChangeFile { change, revision, .. } => {
      // Moving or deleting what is being edited would lose the text or bring the file back when it is saved.
      if let Some(source) = change.source() {
        if holds(&unsaved, &ws_remote::slot(&root, source).map_err(words)?) {
          return Err(tr("remoteSaveFirst").to_string());
        }
      }
      ws_remote::apply_change(&root, &change, &revision, move_file, trash_file).map_err(words)
    }
    Method::ReplacePreview { query, replacement, preserve_case, .. } => {
      ws_remote::replace_preview(&root, &query, &replacement, preserve_case).map_err(crate::search_words::search)
    }
    Method::Replace { query, replacement, preserve_case, files, .. } => {
      ws_remote::replace(&root, &query, &replacement, preserve_case, &files, &unsaved).map_err(crate::search_words::search)
    }
    _ => Err(tr("remoteNoFile").to_string()),
  })
}
