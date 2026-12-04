//! Verifies logical-line editing at selections, mixed boundaries and the end of a buffer.

#[path = "../src/line_edits.rs"]
mod line_edits;

use gpui_kit::base::input::Rope;
use line_edits::{edit, Direction, Operation};
use std::ops::Range;

/// Apply the planned replacement to a string for a deterministic check of the text and selection.
fn apply(source: &str, selection: Range<usize>, operation: Operation, crlf: bool) -> (String, Range<usize>) {
  let edit = edit(&Rope::from(source), selection, operation, crlf).expect("the command should produce an edit");
  let mut result = source.to_owned();
  result.replace_range(edit.range, &edit.text);
  (result, edit.selection)
}

/// Moving wraps neither at the first line nor at the last logical line.
#[test]
fn moving_stops_at_document_boundaries() {
  let text = Rope::from("first\nlast");
  assert!(edit(&text, 0..0, Operation::Move(Direction::Up), false).is_none());
  assert!(edit(&text, 6..6, Operation::Move(Direction::Down), false).is_none());
}

/// A selected block moves without changing its internal newlines or adding an EOF terminator.
#[test]
fn moving_a_block_keeps_its_selection_and_line_endings() {
  let source = "a\r\nβ\r\nc\r\nd";
  assert_eq!(apply(source, 3..10, Operation::Move(Direction::Up), true), ("β\r\nc\r\na\r\nd".into(), 0..7));
  assert_eq!(apply(source, 3..10, Operation::Move(Direction::Down), true), ("a\r\nd\r\nβ\r\nc".into(), 6..11));
}

/// A selection ending at the start of the following line duplicates only the preceding block.
#[test]
fn duplicate_preserves_the_selected_block_and_respects_eof() {
  assert_eq!(apply("one\ntwo\nlast", 4..8, Operation::Duplicate(Direction::Up), false), ("one\ntwo\ntwo\nlast".into(), 4..8));
  assert_eq!(apply("one\ntwo\nlast", 4..8, Operation::Duplicate(Direction::Down), false), ("one\ntwo\ntwo\nlast".into(), 8..12));
  assert_eq!(apply("a\r\nlast", 4..4, Operation::Duplicate(Direction::Down), true), ("a\r\nlast\r\nlast".into(), 10..10));
}

/// Deleting keeps the next or preceding logical line and places the caret on a UTF-8 boundary.
#[test]
fn delete_handles_selected_blocks_crlf_and_the_last_line() {
  assert_eq!(apply("one\r\ntwo\r\nlast", 0..10, Operation::Delete, true), ("last".into(), 0..0));
  assert_eq!(apply("αβ\nsecond", 6..6, Operation::Delete, false), ("αβ".into(), 0..0));
  assert_eq!(apply("one", 1..1, Operation::Delete, false), ("".into(), 0..0));
}

/// Empty logical lines can be duplicated, including the blank buffer and a final newline.
#[test]
fn duplicate_empty_lines_retains_a_working_caret() {
  assert_eq!(apply("", 0..0, Operation::Duplicate(Direction::Down), false), ("\n".into(), 1..1));
  assert_eq!(apply("one\n", 4..4, Operation::Duplicate(Direction::Down), false), ("one\n\n".into(), 5..5));
}
