//! Maps clicks to word ranges in the terminal and diff, and keyboard movement to terminal cells.

use std::ops::Range;
use unicode_width::UnicodeWidthChar as _;

/// Group word characters, whitespace and punctuation as the terminal does for double-click selection.
fn word_kind(character: char) -> u8 {
  if character.is_whitespace() {
    0
  } else if character.is_alphanumeric() || "_-./+~\\".contains(character) {
    // Keep path and flag punctuation in the same selection as the surrounding letters.
    1
  } else {
    2
  }
}

/// Find the word at the UTF-8 byte offset returned by the diff's text layout.
pub(crate) fn word_byte_range(text: &str, byte: usize) -> Option<Range<usize>> {
  let before = text.get(..byte)?;
  let after = text.get(byte..)?;
  let kind = word_kind(after.chars().next()?);
  // Expand to matching character boundaries so highlighting and copy can slice the original line safely.
  let start = before.char_indices().rev().take_while(|&(_, character)| word_kind(character) == kind).last().map_or(byte, |(offset, _)| offset);
  let end = after.chars().take_while(|&character| word_kind(character) == kind).map(char::len_utf8).sum::<usize>();
  Some(start..byte + end)
}

/// Find the terminal cells that belong to the word at the clicked position.
pub(crate) fn word_range(text: &str, column: usize) -> Option<(usize, usize)> {
  let mut cells = Vec::new();
  let mut position = 0;
  for character in text.chars() {
    let width = character.width().unwrap_or(0);
    if width > 0 {
      cells.push((position, position + width, word_kind(character)));
      position += width;
    }
  }
  let index = cells.iter().position(|(start, end, _)| *start <= column && column < *end)?;
  let kind = cells[index].2;
  let mut first = index;
  let mut last = index;
  while first > 0 && cells[first - 1].2 == kind {
    first -= 1;
  }
  while last + 1 < cells.len() && cells[last + 1].2 == kind {
    last += 1;
  }
  Some((cells[first].0, cells[last].1))
}

/// Extends `selection` to `position`, like Shift+click in a browser. After a word or line was
/// selected the far edge snaps to the clicked word; after a plain click it follows the pointer.
/// `text` is the clicked line.
pub(crate) fn extend_selection(
  text: &str,
  selection: ((usize, usize), (usize, usize)),
  position: (usize, usize),
) -> ((usize, usize), (usize, usize)) {
  let (start, end) = if selection.0 <= selection.1 { selection } else { (selection.1, selection.0) };
  let by_word = start != end;
  let word = if by_word { word_range(text, position.1) } else { None };
  if position < start {
    let focus = word.map_or(position, |(first, _)| (position.0, first));
    (end, focus)
  } else {
    let focus = word.map_or(position, |(_, last)| (position.0, last));
    (start, focus)
  }
}

/// Move the selection endpoint across rows and wide terminal cells.
pub(crate) fn move_endpoint(lines: &[String], (line, column): (usize, usize), key: &str) -> (usize, usize) {
  if lines.is_empty() {
    return (0, 0);
  }
  let line = line.min(lines.len() - 1);
  let boundaries = |line: usize| {
    let mut positions = vec![0];
    let mut position = 0;
    for character in lines[line].chars() {
      position += character.width().unwrap_or(0);
      if positions.last().copied() != Some(position) {
        positions.push(position);
      }
    }
    positions
  };
  match key {
    "up" | "down" => {
      let target = if key == "up" { line.saturating_sub(1) } else { (line + 1).min(lines.len() - 1) };
      let positions = boundaries(target);
      (target, positions.iter().copied().take_while(|&position| position <= column).last().unwrap_or(0))
    }
    "left" => boundaries(line).into_iter().take_while(|&position| position < column).last().map(|position| (line, position)).unwrap_or_else(|| {
      if line == 0 {
        (0, 0)
      } else {
        (line - 1, *boundaries(line - 1).last().unwrap_or(&0))
      }
    }),
    "right" => boundaries(line).into_iter().find(|&position| position > column).map(|position| (line, position)).unwrap_or_else(|| {
      if line + 1 < lines.len() {
        (line + 1, 0)
      } else {
        (line, *boundaries(line).last().unwrap_or(&0))
      }
    }),
    _ => (line, column),
  }
}
