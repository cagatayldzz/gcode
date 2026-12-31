//! Writes the transcript. Saves happen in the background, since a long conversation takes a while to write: the view hands what
//! changed to the conversation's [`SaveQueue`], which never waits for the disk. What still waits is written at once before the app
//! or the view goes away, and before a running turn is handed over.

use super::*;
use crate::strings::tr;
use ws_conversation::SaveQueue;

/// The order of the saves of one conversation.
#[derive(Default)]
pub(super) struct Saves {
  queue: SaveQueue,
  /// The write in the background, and the report of its failure.
  task: Option<Task<()>>,
}

impl Saves {
  /// Lets go of the history of `conversation` when all of it is written, along with the copy of it that the queue keeps.
  pub(super) fn release(&mut self, store: &Path, conversation: &mut Conversation) -> bool {
    let released = self.queue.release(store, conversation);
    if released {
      *self = Self::default();
    }
    released
  }
}

impl Chat {
  /// Saves at once, for what must be on disk when this returns.
  pub(super) fn save_now(&mut self) -> Result<(), String> {
    // The drain this may ask for is not needed: the flush writes on this thread.
    self.saves.queue.push(&self.store, &mut self.conversation);
    self.saves.queue.flush().map(drop)
  }

  /// Saves the conversation as it is now, in the background.
  pub(super) fn save_later(&mut self, cx: &mut Context<Self>) {
    // A write that is already on its way takes this change along.
    if !self.saves.queue.push(&self.store, &mut self.conversation) {
      return;
    }
    let queue = self.saves.queue.clone();
    let work = cx.background_executor().spawn(async move { queue.drain() });
    self.saves.task = Some(cx.spawn(async move |_, cx| {
      if let Err(error) = work.await {
        cx.update(|cx| crate::failures::save_failed(tr("commonTheConversation"), error, cx));
      }
    }));
  }

  /// Whether a save in the background has yet to end.
  pub(super) fn save_pending(&self) -> bool {
    self.saves.queue.busy()
  }

  /// Gives up a save that failed, because another app's newer copy was taken in.
  pub(super) fn save_superseded(&self) {
    self.saves.queue.superseded();
  }

  /// Writes now what a background save has yet to write, before the view or the app goes away. No window is left to tell, so a
  /// failure goes to the log.
  pub(crate) fn flush_save(&mut self) {
    if let Err(error) = self.saves.queue.flush() {
      ws_activity::error("conversations", || format!("the conversation was not saved: {error}"));
    }
  }

  /// Stops all saving before the conversation is deleted, and waits for a save that is being written, which would otherwise bring
  /// it back.
  pub(crate) fn stop_saving(&mut self) {
    self.saves.queue.set_deleted(true);
    self.saves.queue.settle();
  }

  /// Stops all saving of a conversation another app has deleted. Nothing is left to wait for.
  pub(crate) fn deleted_elsewhere(&mut self) {
    self.saves.queue.set_deleted(true);
  }

  /// Saves again after deleting failed, with what changed meanwhile.
  pub(crate) fn resume_saving(&mut self, cx: &mut Context<Self>) {
    self.saves.queue.set_deleted(false);
    self.save_later(cx);
  }
}
