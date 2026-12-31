//! Bounding the history kept by conversations that are not on screen (see `history_budget.rs`).

use super::*;
use crate::history_budget::{released, HistoryBudget, HISTORY_BUDGET};

impl Workspace {
  /// Lets go of history beyond the budget once what is being handled is done, so that no conversation is in an update then.
  pub(super) fn bound_histories(&self, cx: &mut Context<Self>) {
    let workspace = cx.weak_entity();
    cx.defer(move |cx| {
      // A window that closed meanwhile has let go of everything.
      let _ = workspace.update(cx, |this, cx| this.release_histories(cx));
    });
  }

  /// Lets go of the history of the conversations off screen that the budget has no room for.
  fn release_histories(&mut self, cx: &mut Context<Self>) {
    let panel = self.panel_chat();
    let off_screen: Vec<_> = self
      .chats
      .iter()
      .filter(|chat| self.shown_chat.as_ref() != Some(*chat) && panel.as_ref() != Some(*chat))
      .filter(|chat| chat.read(cx).conversation.items.is_loaded())
      .cloned()
      .collect();
    let histories: Vec<(u64, usize)> =
      off_screen.iter().map(|chat| (chat.read(cx).visited(), chat.read(cx).conversation.items.retained_bytes())).collect();
    let budget = cx.try_global::<HistoryBudget>().map_or(HISTORY_BUDGET, |budget| budget.0);
    for at in released(&histories, budget) {
      // One that is at work or not saved yet keeps its history and is looked at again the next time.
      off_screen[at].update(cx, |chat, _| chat.release_history());
    }
  }
}
