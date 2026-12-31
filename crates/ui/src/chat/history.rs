//! The history a conversation holds in memory: it is read when something first looks at it, and let go of again once the
//! conversation has not been looked at for a while.

use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

/// Counts the visits of every conversation, so that the order in which they were looked at can be told.
static VISITS: AtomicU64 = AtomicU64::new(1);

impl Chat {
  /// Notes that the conversation is on screen, which makes it the most recently looked at.
  pub(super) fn visit(&mut self) {
    self.visited = VISITS.fetch_add(1, Ordering::Relaxed);
  }

  /// When it was last on screen, as a number that grows with each visit; 0 when it never was.
  pub(crate) fn visited(&self) -> u64 {
    self.visited
  }

  /// Lets go of the history and of what was built to show it. `false` while something still works on it or is not saved: a
  /// running turn, a message or question that waits, background work or a message being changed. The box, what is attached to
  /// it and what the reader folded stay.
  pub(crate) fn release_history(&mut self) -> bool {
    if !self.conversation.items.is_loaded() {
      return true;
    }
    let conversation = &self.conversation;
    let at_work = conversation.working || conversation.pushing || self.checkpoint.is_some() || !self.background_tasks().is_empty();
    let waits = !conversation.waiting.is_empty() || !self.queued.is_empty() || !self.later.is_empty() || self.holds_message();
    let open = self.editing.is_some() || self.commenting.is_some() || self.naming.is_some() || self.resolving.is_some() || self.move_waits;
    if at_work || waits || open || !self.saves.release(&self.store, &mut self.conversation) {
      return false;
    }
    // The list is rebuilt from the history when the conversation is drawn again, and opens at its end as it always does.
    self.rows = Default::default();
    self.list.reset(0);
    self.list.set_follow_mode(FollowMode::Tail);
    self.open_messages.clear();
    self.solved_numbers = None;
    true
  }
}
