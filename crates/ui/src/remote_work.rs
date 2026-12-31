//! What a paired phone does with the work of one conversation: it reviews what approving would publish and approves it, puts
//! files back from a checkpoint and discards the work. Each change names what the phone showed. Git work is `ws_git`'s and the
//! steps are those of the desktop's own dialogs; merging is `remote_tasks`.

use crate::{
  chat::{checkpoint_prefix, Chat},
  host,
  remote_views::Job,
  strings::tr,
  workspace::Workspace,
};
use gpui_kit::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use ws_remote::WorkAction;

/// Runs `act` in the window that holds the conversation with this id.
pub(crate) fn in_window<T>(
  thread: &str,
  cx: &mut App,
  act: impl FnOnce(&mut Workspace, Entity<Chat>, &mut Window, &mut Context<Workspace>) -> Result<T, String>,
) -> Result<T, String> {
  let (chat, _) = host::find(thread, cx)?;
  let id = chat.entity_id();
  let (window, workspace) = host::windows(cx)
    .into_iter()
    .find(|(_, workspace)| workspace.read(cx).remote_chats().iter().any(|held| held.entity_id() == id))
    .ok_or_else(|| tr("remoteGone").to_string())?;
  window.update(cx, |_, window, cx| workspace.update(cx, |this, cx| act(this, chat, window, cx))).map_err(|_| tr("remoteGone").to_string())?
}

/// An answer that is known already.
fn done(answer: Value) -> Job {
  Box::new(move || Ok(answer))
}

/// The files of a restore relative to the conversation's folder, as the phone shows them.
fn shown(folder: &Path, files: &[(PathBuf, String)]) -> Vec<Value> {
  files.iter().map(|(file, why)| json!({ "path": file.strip_prefix(folder).unwrap_or(file), "why": why })).collect()
}

/// Files relative to the conversation's folder.
fn relative<'a>(folder: &Path, files: &'a [PathBuf]) -> Vec<&'a Path> {
  files.iter().map(|file| file.strip_prefix(folder).unwrap_or(file)).collect()
}

/// How a restore ended. A failed one says what is left changed and how to get the earlier files back.
fn restored(folder: &Path, result: Result<ws_git::Restored, ws_git::RestoreFailure>) -> Value {
  match result {
    Ok(restored) => {
      let (changed, skipped) = (restored.changed.len(), relative(folder, &restored.skipped));
      json!({ "ok": true, "changed": changed, "skipped": skipped, "left": [], "recovery": restored.recovery })
    }
    Err(failure) => {
      let left = shown(folder, &failure.left);
      json!({ "ok": false, "changed": 0, "message": failure.reason, "left": left, "recovery": failure.recovery })
    }
  }
}

/// The work that previews, or with `revision` carries out, putting back what changed since the message at `at`.
fn restore(this: &Workspace, chat: &Entity<Chat>, at: usize, revision: Option<String>, cx: &App) -> Result<Job, String> {
  if let Some(reason) = this.work_blocker(chat, cx) {
    return Err(reason);
  }
  let conversation = &chat.read(cx).conversation;
  if !conversation.checkpoints.contains(&at) {
    return Err(tr("checkpointsNoFile").into());
  }
  let files = conversation.files_since(at);
  let folder = conversation.folder.clone();
  let reference = format!("{}{at}", checkpoint_prefix(&conversation.id));
  // Files other conversations of the folder changed too would lose their changes as well, which the phone says.
  // This window is being updated, so its conversations are asked for apart from those of the others.
  let others: Vec<PathBuf> = this
    .remote_chats()
    .iter()
    .cloned()
    .chain(host::conversations(cx).into_iter().map(|(other, _)| other))
    .filter(|other| {
      let other = &other.read(cx).conversation;
      other.id != conversation.id && other.folder == folder && !other.archived && (other.unmerged() || other.working)
    })
    .flat_map(|other| other.read(cx).conversation.own_files())
    .collect();
  Ok(Box::new(move || match revision {
    Some(revision) => Ok(restored(&folder, ws_git::restore_reviewed(&folder, &reference, &files, &revision))),
    None => {
      let preview = ws_git::preview_restore(&folder, &reference, &files)?;
      let root = ws_git::repository_root(&folder)?;
      let shared: Vec<PathBuf> = others.iter().filter_map(|file| file.canonicalize().ok()).collect();
      let listed: Vec<Value> = preview
        .files
        .iter()
        .take(ws_remote::REVIEW_FILES)
        .map(|file| {
          let path = file.path.to_string_lossy();
          let shared = root.join(&file.path).canonicalize().is_ok_and(|place| shared.contains(&place));
          json!({ "path": path, "shared": shared, "patch": ws_remote::work_patch(&path, &file.patch) })
        })
        .collect();
      // A restore that cannot be read in full is not agreed to from a phone.
      let whole = preview.files.len() <= ws_remote::REVIEW_FILES;
      let revision = (whole && !preview.files.is_empty()).then_some(preview.revision);
      Ok(json!({ "files": listed, "total": preview.files.len(), "skipped": preview.skipped, "revision": revision }))
    }
  }))
}

/// The work that gives back the files a restore of this conversation replaced.
fn recover(this: &Workspace, chat: &Entity<Chat>, recovery: String, cx: &App) -> Result<Job, String> {
  if let Some(reason) = this.work_blocker(chat, cx) {
    return Err(reason);
  }
  let conversation = &chat.read(cx).conversation;
  // Only a recovery point of this conversation is taken, never another reference the phone names.
  if !recovery.starts_with(&checkpoint_prefix(&conversation.id)) {
    return Err(tr("remoteGone").into());
  }
  let folder = conversation.folder.clone();
  Ok(Box::new(move || Ok(restored(&folder, ws_git::recover_files(&folder, &recovery)))))
}

/// The work that answers one request about a conversation's work. What changes the branch is started here and goes on in the
/// window.
pub(crate) fn job(thread: &str, action: WorkAction, cx: &mut App) -> Result<Job, String> {
  match action {
    WorkAction::Review { branch, file } => in_window(thread, cx, |this, chat, _, cx| this.remote_work_review(&chat, branch, file, cx)),
    WorkAction::Approve { revision, branch, files } => in_window(thread, cx, |this, chat, window, cx| {
      this.remote_work_approve(chat, revision, branch, files, window, cx).map(|()| done(json!({ "started": true })))
    }),
    WorkAction::RestorePreview { at } => in_window(thread, cx, |this, chat, _, cx| restore(this, &chat, at, None, cx)),
    WorkAction::Restore { at, revision } => in_window(thread, cx, |this, chat, _, cx| restore(this, &chat, at, Some(revision), cx)),
    WorkAction::Recover { recovery } => in_window(thread, cx, |this, chat, _, cx| recover(this, &chat, recovery, cx)),
    WorkAction::DiscardPreview => in_window(thread, cx, |this, chat, _, cx| this.remote_discard_preview(&chat, cx)),
    WorkAction::Discard { revision, delete_branch, close_request } => in_window(thread, cx, |this, chat, window, cx| {
      this.remote_discard(chat, revision, delete_branch, close_request, window, cx).map(|()| done(json!({ "started": true })))
    }),
  }
}
