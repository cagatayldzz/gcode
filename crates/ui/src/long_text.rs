//! How a very long sent message, such as a pasted log, is cut up for drawing. A text element lays out all of its text in every frame
//! it is drawn, so the transcript shows only the start of such a message, and the whole of it in pieces of which those in sight
//! are drawn.

use std::ops::Range;

/// The most lines a message may have and still be shown whole.
const MOST_LINES: usize = 30;

/// The most bytes a message may have and still be shown whole, for long text with few line breaks.
const MOST_BYTES: usize = 3000;

/// How many lines of a longer message are shown before the rest is asked for.
const PREVIEW_LINES: usize = 20;

/// How many bytes of a longer message are shown before the rest is asked for.
const PREVIEW_BYTES: usize = 2000;

/// The most lines one piece of an opened message holds.
const PIECE_LINES: usize = 20;

/// The most bytes one piece of an opened message holds.
const PIECE_BYTES: usize = 2000;

/// The start of `text` when it is too long to be shown whole, else `None`. It looks at no more than the limits, however long the
/// text is, as it is asked in every frame.
pub fn preview(text: &str) -> Option<&str> {
  let many_lines = text.bytes().take(MOST_BYTES).filter(|byte| *byte == b'\n').count() >= MOST_LINES;
  if text.len() <= MOST_BYTES && !many_lines {
    return None;
  }
  Some(&text[..piece_end(text, PREVIEW_LINES, PREVIEW_BYTES).0])
}

/// The ranges of `text` that are drawn one under another. The line break between two pieces belongs to neither of them.
pub fn pieces(text: &str) -> Vec<Range<usize>> {
  let mut found = Vec::new();
  let mut start = 0;
  while start < text.len() {
    let (end, next) = piece_end(&text[start..], PIECE_LINES, PIECE_BYTES);
    found.push(start..start + end);
    start += next;
  }
  found
}

/// Where the first piece of `text` ends and where the next one starts, for a piece of at most `lines` lines and `bytes` bytes.
fn piece_end(text: &str, lines: usize, bytes: usize) -> (usize, usize) {
  let mut limit = text.len().min(bytes);
  // A cut must not split a character.
  while !text.is_char_boundary(limit) {
    limit -= 1;
  }
  let head = &text[..limit];
  if let Some((end, _)) = head.match_indices('\n').nth(lines - 1) {
    return (end, end + 1);
  }
  if limit == text.len() {
    return (limit, limit);
  }
  // Break between lines, else between words, and only inside a word when there is no other place.
  match head.rfind('\n').or_else(|| head.rfind(' ')) {
    Some(end) if end > 0 => (end, end + 1),
    _ => (limit, limit),
  }
}
