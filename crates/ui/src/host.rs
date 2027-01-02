//! What mobile access serves (projects, conversations and their assistants) and who owns it. The workspace of a window holds all
//! of it, so while the server listens the last window is put out of sight instead of destroyed: turns go on, the phone still
//! reaches them, and bringing the window back shows the same conversations without starting a second assistant. The rest of
//! mobile access asks here and does not look for windows itself.

use crate::chat::Chat;
use crate::remote::RemoteAccess;
use crate::strings::tr;
use crate::workspace::Workspace;
use gpui_kit::*;
use std::{
  collections::BTreeMap,
  path::{Path, PathBuf},
};

/// The windows of the application with their workspaces. A window that is being updated cannot be read and is left out.
pub(crate) fn windows(cx: &App) -> Vec<(AnyWindowHandle, Entity<Workspace>)> {
  cx.windows()
    .into_iter()
    .filter_map(|handle| {
      let root = handle.downcast::<gpui_kit::base::Root>()?.read(cx).ok()?;
      let workspace = root.view().clone().downcast::<Workspace>().ok()?;
      Some((handle, workspace))
    })
    .collect()
}

/// The listed projects, by path with their names.
pub(crate) fn projects(cx: &App) -> BTreeMap<String, String> {
  windows(cx).into_iter().flat_map(|(_, workspace)| workspace.read(cx).remote_projects()).collect()
}

/// The ids of the profiles whose windows list each project, by path.
pub(crate) fn memberships(cx: &App) -> BTreeMap<PathBuf, Vec<String>> {
  let mut found: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
  for (_, workspace) in windows(cx) {
    let workspace = workspace.read(cx);
    let profile = workspace.remote_profile();
    for (path, _) in workspace.remote_projects() {
      found.entry(PathBuf::from(path)).or_default().push(profile.clone());
    }
  }
  found
}

/// Says on a conversation's line which profiles show it: those listing its project. One without a project belongs to every
/// profile and is left unmarked.
pub(crate) fn tag_profiles(line: &mut serde_json::Value, project: &Path, memberships: &BTreeMap<PathBuf, Vec<String>>) {
  if project != crate::workspace::threads_dir() {
    line["profiles"] = serde_json::json!(memberships.get(project).cloned().unwrap_or_default());
  }
}

/// Every copy of every conversation with the name of its project. Each window holds its own copy.
pub(crate) fn conversations(cx: &App) -> Vec<(Entity<Chat>, String)> {
  windows(cx)
    .into_iter()
    .flat_map(|(_, workspace)| {
      let workspace = workspace.read(cx);
      let named = |chat: &Entity<Chat>| (chat.clone(), workspace.remote_project_name(&chat.read(cx).conversation.project));
      workspace.remote_chats().iter().map(named).collect::<Vec<_>>()
    })
    .collect()
}

/// The conversation with this id and the name of its project. The copy at work on it comes first.
pub(crate) fn find(id: &str, cx: &App) -> Result<(Entity<Chat>, String), String> {
  conversations(cx)
    .into_iter()
    .filter(|(chat, _)| chat.read(cx).conversation.id == id)
    .max_by_key(|(chat, _)| {
      let conversation = &chat.read(cx).conversation;
      (!conversation.waiting.is_empty(), conversation.working, conversation.updated)
    })
    .ok_or_else(|| tr("remoteGone").to_string())
}

/// The first window that lists the project, with its workspace. A phone never names a folder of its own.
fn listing(project: &str, cx: &App) -> Result<(AnyWindowHandle, Entity<Workspace>), String> {
  let listed = |workspace: &Entity<Workspace>| workspace.read(cx).remote_projects().iter().any(|(path, _)| path == project);
  windows(cx).into_iter().find(|(_, workspace)| listed(workspace)).ok_or_else(|| tr("remoteNoProject").to_string())
}

/// What a conversation in a listed project can be started with.
pub(crate) fn start_options(project: &str, cx: &mut App) -> Result<ws_remote::StartOptions, String> {
  let (_, workspace) = listing(project, cx)?;
  Ok(workspace.update(cx, |this, cx| this.remote_start_options(Path::new(project), cx)))
}

/// What the message box of a conversation offers, with the limits of its account.
pub(crate) fn composer(thread: &str, cx: &App) -> Result<serde_json::Value, String> {
  let (chat, _) = find(thread, cx)?;
  let project = chat.read(cx).conversation.project.to_string_lossy().into_owned();
  let (mut composer, account) = chat.read(cx).remote_composer(cx)?;
  // A conversation outside every listed project has no window to meter it by.
  let windows = listing(&project, cx).map(|(_, workspace)| workspace.read(cx).remote_limits(&account, cx)).unwrap_or_default();
  composer["windows"] = serde_json::json!(windows);
  Ok(composer)
}

/// Starts a conversation in a listed project with what the settings say and returns its id.
pub(crate) fn start(project: String, message: String, cx: &mut App) -> Result<String, String> {
  start_chosen(project, message, None, cx)
}

/// The same with what the phone picked; without a choice the settings are used.
pub(crate) fn start_chosen(project: String, message: String, choice: Option<ws_remote::StartChoice>, cx: &mut App) -> Result<String, String> {
  let (window, workspace) = listing(&project, cx)?;
  let started =
    window.update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.remote_start(PathBuf::from(project), message, choice, window, cx)));
  started.map_err(|_| tr("remoteNoProject").to_string())?
}

/// Closes a window on the user's request. While phones are served, the last one is hidden and keeps what it owns; switching
/// mobile access off ends the service, after which closing destroys the window as usual.
pub(crate) fn close_window(window: &mut Window, cx: &mut App) {
  let this = window.window_handle().window_id();
  // The window being closed is in an update and so not among those that can be read.
  let last = windows(cx).iter().all(|(handle, _)| handle.window_id() == this);
  if !last || !cx.try_global::<RemoteAccess>().is_some_and(RemoteAccess::serving) {
    window.remove_window();
  } else if cfg!(target_os = "macos") {
    // A single window cannot be hidden, but the app can; the Dock icon brings it back.
    cx.hide();
  } else {
    window.minimize_window();
  }
}
