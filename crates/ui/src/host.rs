//! What mobile access serves (projects, conversations and their assistants) and who owns it. The workspace of a window holds all
//! of it, so while the server listens the last window is put out of sight instead of destroyed: turns go on, the phone still
//! reaches them, and bringing the window back shows the same conversations without starting a second assistant. The rest of
//! mobile access asks here and does not look for windows itself.

use crate::chat::Chat;
use crate::remote::RemoteAccess;
use crate::strings::tr;
use crate::workspace::Workspace;
use gpui_kit::*;
use std::{collections::BTreeMap, path::PathBuf};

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

/// Starts a conversation in a listed project and returns its id. A phone never names a folder of its own.
pub(crate) fn start(project: String, message: String, cx: &mut App) -> Result<String, String> {
  let gone = || tr("remoteNoProject").to_string();
  let listed = |workspace: &Entity<Workspace>| workspace.read(cx).remote_projects().iter().any(|(path, _)| *path == project);
  let (window, workspace) = windows(cx).into_iter().find(|(_, workspace)| listed(workspace)).ok_or_else(gone)?;
  let started = window.update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.remote_start(PathBuf::from(project), message, window, cx)));
  started.map_err(|_| gone())?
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
