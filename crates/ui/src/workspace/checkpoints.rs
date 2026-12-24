//! Putting the files a conversation changed back to how they were before one of its messages.

use super::*;
use crate::chat::{checkpoint_prefix, Chat};
use crate::strings::{tr, trf};
use gpui_kit::component::notification::Notification;

/// How many files the question names one by one.
const NAMED: usize = 8;

/// The kind of the notification after a restore, which holds its Undo.
struct Restored;

impl Workspace {
  /// Asks before putting back what changed since the message at `at`, naming the files.
  pub(super) fn confirm_restore(&mut self, chat: Entity<Chat>, at: usize, window: &mut Window, cx: &mut Context<Self>) {
    let conversation = &chat.read(cx).conversation;
    let files = conversation.files_since(at);
    if files.is_empty() {
      window.push_notification(Notification::info(tr("No file was changed by this conversation since that message.")), cx);
      return;
    }
    let folder = conversation.folder.clone();
    let reference = format!("{}{at}", checkpoint_prefix(&conversation.id));
    let named = files.iter().take(NAMED).map(|file| file.strip_prefix(&folder).unwrap_or(file).display().to_string()).collect::<Vec<_>>();
    let more = if files.len() > NAMED { trf(" and {} more", &[&(files.len() - NAMED)]) } else { String::new() };
    let asked: SharedString = trf(
      "These files go back to how they were before the message, also where somebody else changed them since: {}{more}.",
      &[&(named.join(", ")), &more],
    )
    .into();
    let workspace = cx.entity();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, folder, reference, files) = (workspace.clone(), folder.clone(), reference.clone(), files.clone());
      alert
        .centered_modal()
        .title(tr("Restore files?"))
        .description(asked.clone())
        .confirm()
        .ok_text(tr("Restore"))
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
          let (folder, reference, files) = (folder.clone(), reference.clone(), files.clone());
          workspace.update(cx, |this, cx| this.restore_files(folder, reference, files, true, window, cx));
          true
        })
    });
  }

  /// Puts `files` back from the checkpoint off the interface thread. With `undoable` the files as they are now are saved first,
  /// and the notification offers to bring them back.
  fn restore_files(&mut self, folder: PathBuf, reference: String, files: Vec<PathBuf>, undoable: bool, window: &mut Window, cx: &mut Context<Self>) {
    let before = format!("{reference}-before-restore");
    let (from, saved, of) = (folder.clone(), before.clone(), files.clone());
    let work = cx.background_executor().spawn(async move {
      if undoable {
        ws_git::take_checkpoint(&from, &saved)?;
      }
      ws_git::restore_checkpoint(&from, &reference, &of)
    });
    cx.spawn_in(window, async move |this, cx| {
      let restored = work.await;
      let _ = this.update_in(cx, |this, window, cx| match restored {
        Ok(changed) => {
          let said = trf("{} files restored.", &[&changed.len()]);
          let mut notification = Notification::info(said).id::<Restored>();
          if undoable && !changed.is_empty() {
            let workspace = cx.entity();
            notification = notification.action(move |_, _, cx| {
              let (workspace, folder, before, files) = (workspace.clone(), folder.clone(), before.clone(), changed.clone());
              Button::new("restore-undo").label(tr("Undo")).on_click(cx.listener(move |note, _, window, cx| {
                let (folder, before, files) = (folder.clone(), before.clone(), files.clone());
                workspace.update(cx, |this, cx| this.restore_files(folder, before, files, false, window, cx));
                note.dismiss(window, cx);
              }))
            });
          }
          window.push_notification(notification, cx);
          this.refresh_after_change(cx);
        }
        Err(error) => window.push_notification(crate::failure(trf("The files were not restored: {error}", &[&error])), cx),
      });
    })
    .detach();
  }
}
