//! What the paired phone looks at without changing anything: the files and the repository of a project or a conversation, and
//! the terminals. Folders are resolved from what the computer lists, so a phone never names a folder of its own.

use crate::host;
use crate::strings::tr;
use gpui_kit::*;
use serde_json::{json, Value};
use std::path::PathBuf;
use ws_remote::{BrowseError, Method, Place};

/// The rows of a terminal sent to the phone, from the end.
const SCREEN_LINES: usize = 500;

/// Work that answers a request off the interface thread.
pub(crate) type Job = Box<dyn FnOnce() -> Result<Value, String> + Send>;

/// The words for why something cannot be shown.
fn words(error: BrowseError) -> String {
  match error {
    BrowseError::Missing => tr("remoteNoFile"),
    BrowseError::Binary => tr("remoteNotText"),
    BrowseError::NoRepository => tr("remoteNoRepository"),
  }
  .to_string()
}

/// The folder a place means: a listed project, or where a conversation works.
fn root(place: &Place, cx: &App) -> Result<PathBuf, String> {
  if let Some(thread) = &place.thread {
    let (chat, _) = host::find(thread, cx)?;
    let conversation = &chat.read(cx).conversation;
    // The changed files a conversation lists are named from the top of their repository.
    let changed = conversation.current_turn().and_then(|turn| conversation.turn_changes.get(&turn));
    return Ok(changed.map_or_else(|| conversation.folder.clone(), |changes| changes.root.clone()));
  }
  let project = place.project.as_deref().unwrap_or_default();
  listed(project, cx)?;
  Ok(PathBuf::from(project))
}

/// Refuses a project the computer does not list.
fn listed(project: &str, cx: &App) -> Result<(), String> {
  if host::projects(cx).contains_key(project) {
    Ok(())
  } else {
    Err(tr("remoteNoProject").to_string())
  }
}

/// The work for a request that reads the disk; `None` for every other request.
pub(crate) fn job(method: &Method, cx: &App) -> Option<Result<Job, String>> {
  Some(match method {
    Method::Folder { place, path } => root(place, cx).map(|root| {
      let path = path.clone();
      Box::new(move || ws_remote::folder(&root, &path).map_err(words)) as Job
    }),
    Method::File { place, path } => root(place, cx).map(|root| {
      let path = path.clone();
      Box::new(move || ws_remote::file(&root, &path).map_err(words)) as Job
    }),
    Method::Git { place } => root(place, cx).map(|root| Box::new(move || ws_remote::git_state(&root).map_err(words)) as Job),
    _ => return None,
  })
}

/// The folder whose terminals a request means: a listed project's, or the home folder for an empty name.
fn terminal_root(project: &str, cx: &App) -> Result<PathBuf, String> {
  if project.is_empty() {
    return std::env::home_dir().ok_or_else(|| tr("remoteNoProject").to_string());
  }
  listed(project, cx)?;
  Ok(PathBuf::from(project))
}

/// The open terminals of a project, in every window.
pub(crate) fn terminals(project: &str, cx: &App) -> Result<Value, String> {
  let root = terminal_root(project, cx)?;
  let listed: Vec<Value> = host::windows(cx)
    .into_iter()
    .flat_map(|(_, workspace)| workspace.read(cx).remote_terminals(&root))
    .map(|terminal| {
      let id = terminal.entity_id().as_u64().to_string();
      let terminal = terminal.read(cx);
      let program = terminal.program().filter(|_| terminal.has_foreground_job());
      json!({ "id": id, "title": terminal.title(), "program": program })
    })
    .collect();
  Ok(json!({ "terminals": listed }))
}

/// What one terminal shows now.
pub(crate) fn screen(project: &str, id: &str, cx: &App) -> Result<Value, String> {
  let root = terminal_root(project, cx)?;
  host::windows(cx)
    .into_iter()
    .flat_map(|(_, workspace)| workspace.read(cx).remote_terminals(&root))
    .find(|terminal| terminal.entity_id().as_u64().to_string() == id)
    .map(|terminal| json!({ "text": terminal.read(cx).redacted_tail(SCREEN_LINES) }))
    .ok_or_else(|| tr("remoteNoTerminal").to_string())
}
