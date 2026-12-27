//! Keeps the list on screen in step with the items of [`crate::chat_rows`].

use super::*;
use crate::chat_rows::State;
pub(super) use crate::chat_rows::{running_tool, Part, Row};

// The list's side of the items.
impl Chat {
  /// Brings the list in step with the transcript. Only the items that differ are replaced.
  pub(super) fn sync_list(&mut self, cx: &App) {
    let state = State {
      working: self.conversation.working,
      writing: !self.conversation.writing.is_empty(),
      expanded: self.settings.read(cx).preferences.expand_tool_steps,
    };
    for splice in self.rows.sync(&mut self.conversation.items, state, &self.open_turns) {
      // A reader inside what is replaced, such as text that was arriving or work that folds as its turn ends, stays as far into the
      // list as they were. The list alone would move them to the start of the replaced items.
      let top = self.list.logical_scroll_top();
      let inside = !self.list.is_following_tail() && splice.replaced.contains(&top.item_ix);
      let first = splice.replaced.start;
      self.list.splice(splice.replaced, splice.count);
      // The item before the change may look different with what now follows it.
      self.list.remeasure_items(first.saturating_sub(1)..first);
      if inside && top.item_ix < self.list.item_count() {
        self.list.scroll_to(top);
      }
    }
  }
}
