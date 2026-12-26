//! Putting the files a conversation changed back to how they were before one of its messages.

use super::*;
use crate::chat::{checkpoint_prefix, Chat};
use crate::strings::{tr, trf};
use gpui_kit::component::notification::Notification;

/// How many files the question names one by one.
const NAMED: usize = 8;

/// The kind of the notification after a restore, which holds its Undo.
struct Restored;

/// The kind of the notification after a restore that failed, which holds the way to recover.
struct Unfinished;

/// Where the files of a restore come from.
#[derive(Clone)]
enum Source {
  /// The checkpoint of a message, for the files the conversation changed since.
  Checkpoint(String, Vec<PathBuf>),
  /// What an earlier restore replaced.
  Recovery(String),
}

impl Workspace {
  /// Asks before putting back what changed since the message at `at`, naming the files.
  pub(super) fn confirm_restore(&mut self, chat: Entity<Chat>, at: usize, window: &mut Window, cx: &mut Context<Self>) {
    let conversation = &chat.read(cx).conversation;
    let files = conversation.files_since(at);
    if files.is_empty() {
      window.push_notification(Notification::info(tr("checkpointsNoFile")), cx);
      return;
    }
    let folder = conversation.folder.clone();
    let reference = format!("{}{at}", checkpoint_prefix(&conversation.id));
    let named = files.iter().take(NAMED).map(|file| file.strip_prefix(&folder).unwrap_or(file).display().to_string()).collect::<Vec<_>>();
    let more = if files.len() > NAMED { trf("commonAndMore", &[&(files.len() - NAMED)]) } else { String::new() };
    let asked: SharedString = trf("checkpointsFilesGoBack", &[&(named.join(", ")), &more]).into();
    let workspace = cx.entity();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, folder, reference, files) = (workspace.clone(), folder.clone(), reference.clone(), files.clone());
      alert
        .centered_modal()
        .title(tr("checkpointsRestoreFiles"))
        .description(asked.clone())
        .confirm()
        .ok_text(tr("commonRestore"))
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
          let (folder, reference, files) = (folder.clone(), reference.clone(), files.clone());
          workspace.update(cx, |this, cx| this.restore_files(folder, Source::Checkpoint(reference, files), window, cx));
          true
        })
    });
  }

  /// Puts files back off the interface thread. The files as they are now are saved first, so that the notification can offer
  /// to bring them back: as Undo after a restore, and to recover or try again after a failure.
  fn restore_files(&mut self, folder: PathBuf, source: Source, window: &mut Window, cx: &mut Context<Self>) {
    let (from, of) = (folder.clone(), source.clone());
    let work = cx.background_executor().spawn(async move {
      match of {
        Source::Checkpoint(reference, files) => ws_git::restore_checkpoint(&from, &reference, &files),
        Source::Recovery(reference) => ws_git::recover_files(&from, &reference),
      }
    });
    cx.spawn_in(window, async move |this, cx| {
      let restored = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        match restored {
          Ok(restored) => {
            let said = trf("checkpointsFilesRestored", &[&restored.changed.len()]);
            let mut notification = Notification::info(said);
            // Keyed by the recovery point, so that a later restore does not take this Undo away.
            if let (Source::Checkpoint(..), Some(recovery)) = (&source, restored.recovery) {
              notification = notification.id1::<Restored>(SharedString::from(recovery.clone()));
              notification = this.offering_recovery(notification, "commonUndo", folder, recovery, cx);
            }
            window.push_notification(notification, cx);
          }
          Err(failure) => {
            // After a failed Undo the same point is tried again: it holds what the user asked for.
            let retried = matches!(source, Source::Recovery(_));
            let recovery = match source {
              Source::Recovery(reference) => Some(reference),
              Source::Checkpoint(..) => failure.recovery,
            };
            let left = failure.left.iter().map(|(file, why)| format!("{} ({why})", file.strip_prefix(&folder).unwrap_or(file).display()));
            let left = left.collect::<Vec<_>>().join(", ");
            let said = match &recovery {
              Some(recovery) if !left.is_empty() => trf("checkpointsFilesLeft", &[&failure.reason, &left, recovery]),
              _ => trf("checkpointsFilesNot", &[&failure.reason]),
            };
            let mut notification = crate::failure(said);
            // A restore that was rolled back has nothing to recover; a failed Undo has to stay within reach.
            if let Some(recovery) = recovery.filter(|_| retried || !left.is_empty()) {
              let label = if left.is_empty() { "commonTryAgain" } else { "checkpointsRecover" };
              notification = notification.id1::<Unfinished>(SharedString::from(recovery.clone())).autohide(false);
              notification = this.offering_recovery(notification, label, folder, recovery, cx);
            }
            window.push_notification(notification, cx);
          }
        }
        // Also after a failure, which may have left files changed.
        this.refresh_after_change(cx);
      });
    })
    .detach();
  }

  /// Gives `notification` a button that brings back the files saved at `recovery`.
  fn offering_recovery(
    &self,
    notification: Notification,
    label: &'static str,
    folder: PathBuf,
    recovery: String,
    cx: &mut Context<Self>,
  ) -> Notification {
    let workspace = cx.entity();
    notification.action(move |_, _, cx| {
      let (workspace, folder, recovery) = (workspace.clone(), folder.clone(), recovery.clone());
      Button::new("restore-recover").label(tr(label)).on_click(cx.listener(move |note, _, window, cx| {
        let (folder, recovery) = (folder.clone(), recovery.clone());
        workspace.update(cx, |this, cx| this.restore_files(folder, Source::Recovery(recovery), window, cx));
        note.dismiss(window, cx);
      }))
    })
  }
}
