//! Writes the transcript. Saves happen in the background, since a long conversation takes a while to write; a lock and a count keep
//! an older copy from ever replacing a newer one. What still waits is written at once before the app or the view goes away.

use super::*;
use crate::strings::tr;
use std::sync::{Arc, Mutex, PoisonError};

/// What has reached the file.
#[derive(Default)]
struct Written {
  /// The newest revision on disk.
  revision: u64,
  /// The conversation was deleted: nothing may bring its file back.
  gone: bool,
}

/// The order of the saves of one conversation.
#[derive(Default)]
pub(super) struct Saves {
  revision: u64,
  written: Arc<Mutex<Written>>,
  /// The save in the background; a newer one replaces one that has not started.
  task: Option<Task<()>>,
}

impl Chat {
  /// Saves at once, for what must be on disk when this returns.
  pub(super) fn save_now(&mut self) -> Result<(), String> {
    self.saves.revision += 1;
    let mut written = self.saves.written.lock().unwrap_or_else(PoisonError::into_inner);
    if written.gone {
      return Ok(());
    }
    save(&self.store, &self.conversation)?;
    written.revision = self.saves.revision;
    Ok(())
  }

  /// Saves a copy of the conversation as it is now, in the background.
  pub(super) fn save_later(&mut self, cx: &mut Context<Self>) {
    self.saves.revision += 1;
    let (revision, written) = (self.saves.revision, self.saves.written.clone());
    let (store, conversation) = (self.store.clone(), self.conversation.clone());
    let work = cx.background_executor().spawn(async move {
      let mut written = written.lock().unwrap_or_else(PoisonError::into_inner);
      if written.gone || written.revision >= revision {
        return Ok(());
      }
      save(&store, &conversation)?;
      written.revision = revision;
      Ok::<_, String>(())
    });
    self.saves.task = Some(cx.spawn(async move |_, cx| {
      if let Err(error) = work.await {
        cx.update(|cx| crate::failures::save_failed(tr("commonTheConversation"), error, cx));
      }
    }));
  }

  /// Whether a save in the background has yet to end.
  pub(super) fn save_pending(&self) -> bool {
    self.saves.task.as_ref().is_some_and(|task| !task.is_ready())
  }

  /// Writes now what a background save has yet to write, before the view or the app goes away. No window is left to tell, so a
  /// failure goes to the log.
  pub(crate) fn flush_save(&mut self) {
    if !self.save_pending() {
      return;
    }
    if let Err(error) = self.save_now() {
      eprintln!("Could not save the conversation: {error}");
    }
  }

  /// Stops all saving before the file is deleted, or allows it again when deleting failed. Waits for a save that is being written.
  pub(crate) fn set_deleted(&mut self, deleted: bool) {
    self.saves.written.lock().unwrap_or_else(PoisonError::into_inner).gone = deleted;
  }
}
