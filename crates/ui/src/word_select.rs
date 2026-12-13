//! Extends a selection made by Shift+click to whole words, so that a click anywhere in a word includes all of it.

use gpui_kit::base::input::{Rope, RopeExt as _};
use std::ops::Range;

/// The word that touches `offset`, also when the offset is the end of the text; `None` on whitespace and punctuation.
fn word_at(text: &Rope, offset: usize) -> Option<Range<usize>> {
  if let Some(word) = text.word_range(offset) {
    return Some(word);
  }
  // At the very end of the text there is no character to the right, so the word that ends there is the one that was clicked.
  let last = text.chars_at(offset).reversed().next()?;
  text.word_range(offset.checked_sub(last.len_utf8())?)
}

/// The selection after a Shift+click, given the selection the editor made up to the exact character under the pointer.
///
/// The end that moved (the start when `reversed`, the end otherwise) grows to the edge of the word it is in, away from the other end,
/// which stays where it was. `None` when there is nothing to change: an empty selection, a click that is not on a word, or a word
/// that the selection already covers.
pub(crate) fn extend_to_word(text: &Rope, selection: Range<usize>, reversed: bool) -> Option<Range<usize>> {
  if selection.is_empty() {
    return None;
  }
  // The end that the click moved.
  let head = if reversed { selection.start } else { selection.end };
  let word = word_at(text, head)?;
  let extended = if reversed { word.start.min(selection.start)..selection.end } else { selection.start..word.end.max(selection.end) };
  (extended != selection).then_some(extended)
}
