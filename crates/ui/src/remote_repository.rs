//! A paired phone's look at a project's history and branches, and its merges, rebases and conflicts. Bookmarks and unsaved
//! editor text are taken on the interface thread; Git is read and run off it.

use crate::host;
use crate::remote_views::{listed, Job};
use crate::strings::tr;
use gpui_kit::*;
use serde_json::json;
use std::path::PathBuf;
use ws_remote::RepositoryAction;

/// The work for one request about the repository of the listed project `project`.
pub(crate) fn job(project: &str, action: &RepositoryAction, cx: &mut App) -> Result<Job, String> {
  listed(project, cx)?;
  let root = PathBuf::from(project);
  let workspace = host::windows(cx)
    .into_iter()
    .map(|(_, workspace)| workspace)
    .find(|workspace| workspace.read(cx).remote_projects().iter().any(|(path, _)| path == project))
    .ok_or_else(|| tr("remoteNoProject").to_string())?;
  // A bookmark is part of the window's list of projects, so it is changed here, as the desktop's graph changes it.
  if let RepositoryAction::Bookmark { commit, bookmarked } = action {
    workspace.update(cx, |workspace, cx| workspace.set_bookmark(&root, commit, *bookmarked, cx));
    return Ok(Box::new(|| Ok(json!({}))));
  }
  // Writing a resolution over a file that an editor holds unsaved text of would let a later save undo it.
  if let Some(file) = action.written_file() {
    let top = ws_git::repository_root(&root).unwrap_or_else(|_| root.clone());
    let target = top.join(file);
    let target = [target.canonicalize().unwrap_or(target)];
    if host::windows(cx).into_iter().any(|(_, workspace)| workspace.read(cx).remote_unsaved_among(&target, cx).is_some()) {
      return Err(tr("remoteSaveFirst").to_string());
    }
  }
  let bookmarks = workspace.read(cx).remote_bookmarks(&root);
  let action = action.clone();
  Ok(Box::new(move || ws_remote::repository(&root, &action, &bookmarks)))
}
