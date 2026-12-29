//! Finding the next place a selected text occurs, for "Add Next Occurrence" (⌘D). Works on the buffer and byte offsets, and reads
//! only as far as it has to.

use crate::rope_search;
use gpui_kit::base::input::Rope;
use std::ops::Range;

/// Identify characters that can extend an editor word selection.
fn is_word(character: char) -> bool {
  character.is_alphanumeric() || character == '_'
}

/// The word the offset is in or touches, or `None` when it is between non-word characters.
pub(crate) fn word_at(text: &Rope, offset: usize) -> Option<Range<usize>> {
  let offset = offset.min(text.len());
  let length = |characters: &mut dyn Iterator<Item = char>| characters.take_while(|c| is_word(*c)).map(char::len_utf8).sum::<usize>();
  let start = offset - length(&mut text.chars_at(offset).reversed());
  let end = offset + length(&mut text.chars_at(offset));
  (start < end).then_some(start..end)
}

/// The next occurrence of `needle` at or after `from`, continuing from the top of the text when there is none below.
pub(crate) fn next_occurrence(text: &Rope, needle: &str, from: usize) -> Option<Range<usize>> {
  if needle.is_empty() {
    return None;
  }
  let from = from.min(text.len());
  let found = rope_search::find(text, needle, from).or_else(|| rope_search::find(text, needle, 0))?;
  Some(found..found + needle.len())
}
