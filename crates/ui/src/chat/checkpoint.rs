//! The files are saved before each turn, so that what the turn did to them can be taken back.

use super::*;

/// Where the checkpoints of a conversation are kept in its repository.
pub(crate) fn checkpoint_prefix(conversation: &str) -> String {
  format!("refs/{}/checkpoints/{conversation}/", ws_product::slug())
}

impl Chat {
  /// Saves the files as they are before the message just added, off the interface thread; the message waits for it. A folder
  /// outside Git has nothing to save to.
  pub(super) fn take_checkpoint(&mut self, cx: &mut Context<Self>) {
    let folder = self.conversation.folder.clone();
    if ws_git::repository_root(&folder).is_err() {
      return;
    }
    let at = self.conversation.items.len().saturating_sub(1);
    let reference = format!("{}{at}", checkpoint_prefix(&self.conversation.id));
    let work = cx.background_executor().spawn(async move { ws_git::take_checkpoint(&folder, &reference) });
    self.checkpoint = Some(cx.spawn(async move |this, cx| {
      let taken = work.await;
      let _ = this.update(cx, |this, cx| {
        this.checkpoint = None;
        match taken {
          Ok(()) => {
            this.conversation.checkpoints.insert(at);
          }
          // The turn goes on; only its way back is missing.
          Err(error) => ws_activity::error("git", || format!("no checkpoint was taken: {error}")),
        }
        // Without a process the lines wait for the one that is being started.
        if this.process.is_some() {
          this.flush(cx);
        }
        cx.notify();
      });
    }));
  }
}
