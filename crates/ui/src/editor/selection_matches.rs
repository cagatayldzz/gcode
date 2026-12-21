//! Passive highlights for other occurrences of a selected word.

use super::*;
use gpui_kit::base::input::{RangeDecoration, RangeDecorationStyle, SearchMatcher};

/// Observe cursor and selection changes for a ready editor buffer.
pub(super) fn observe(state: &Entity<EditorState>, cx: &mut Context<EditorPanel>) -> Subscription {
  let decorations = state.update(cx, |state, cx| state.create_range_decorations_collection(Vec::new(), cx));
  let mut last_selection = None;
  let mut pending = None;
  cx.observe(state, move |_, state, cx| {
    // Repaint dependent UI, including the cursor position on the path row, on cursor movement.
    cx.notify();
    let editor = state.read(cx);
    let range = editor.selected_range();
    let color = crate::theme::colors(cx).link.opacity(0.24);
    let selection = (!range.is_empty() && !editor.search_session().is_active()).then(|| (range, editor.display_map().version(), color));
    // Decoration updates and cursor blinking also notify. Only rescan when the range or the buffer changes.
    if selection == last_selection {
      return;
    }
    last_selection = selection.clone();
    let snapshot = selection.map(|(range, version, color)| (editor.text().clone(), range, version, color));
    // Remove stale highlights immediately and cancel any scan for a previous selection.
    drop(pending.take());
    decorations.clear(cx);
    let Some((text, range, version, color)) = snapshot else { return };
    let decorations = decorations.clone();
    let state = state.downgrade();
    pending = Some(cx.spawn(async move |panel, cx| {
      // Wait for drag selections to settle, then search off the UI thread.
      cx.background_executor().timer(Duration::from_millis(80)).await;
      let selected = range.clone();
      let matches = cx
        .background_executor()
        .spawn(async move {
          // Ignore line and paragraph selections. Word matches include fragments inside longer identifiers.
          let word = text.slice(selected.clone());
          if !word.chars().all(|character| character.is_alphanumeric() || character == '_') {
            return Vec::new();
          }
          let mut matcher = SearchMatcher::new();
          matcher.update(&text);
          matcher.update_query(&word.to_string(), true);
          matcher
            .matched_ranges()
            .iter()
            .filter(|candidate| **candidate != selected)
            .cloned()
            .map(|range| RangeDecoration::new(range).with_style(RangeDecorationStyle::Fill).with_color(color))
            .collect()
        })
        .await;
      let _ = panel.update(cx, |_, cx| {
        let Some(state) = state.upgrade() else { return };
        let editor = state.read(cx);
        // A newer edit, selection or Find session must not receive an older result.
        if editor.display_map().version() == version && editor.selected_range() == range && !editor.search_session().is_active() {
          decorations.set(matches, cx);
        }
      });
    }));
  })
}
