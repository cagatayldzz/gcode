//! Checks word boundaries and navigation between occurrences using UTF-8 byte offsets.

#[path = "../src/rope_search.rs"]
mod rope_search;

#[path = "../src/occurrences.rs"]
mod occurrences;

use gpui_kit::base::input::Rope;
use occurrences::*;

#[test]
fn the_word_under_the_cursor_includes_its_edges() {
  let text = Rope::from("let foo_bar = 1;");
  assert_eq!(word_at(&text, 6), Some(4..11));
  assert_eq!(word_at(&text, 4), Some(4..11));
  assert_eq!(word_at(&text, 11), Some(4..11));
  assert_eq!(word_at(&Rope::from("a  b"), 2), None);
}

#[test]
fn the_next_occurrence_follows_the_cursor_and_wraps_around() {
  let text = Rope::from("ab x ab y ab");
  assert_eq!(next_occurrence(&text, "ab", 2), Some(5..7));
  assert_eq!(next_occurrence(&text, "ab", 7), Some(10..12));
  assert_eq!(next_occurrence(&text, "ab", 12), Some(0..2));
  assert_eq!(next_occurrence(&text, "zz", 0), None);
  assert_eq!(next_occurrence(&text, "", 0), None);
}

#[test]
fn offsets_stay_on_character_boundaries() {
  let text = Rope::from("çağ çağ");
  assert_eq!(word_at(&text, 2), Some(0..5));
  assert_eq!(next_occurrence(&text, "çağ", 5), Some(6..11));
}

/// A buffer is stored in pieces: a match that crosses from one into the next is still found.
#[test]
fn occurrences_are_found_across_the_pieces_of_a_large_buffer() {
  let text = "çağ needle ".repeat(2_000);
  let buffer = Rope::from(text.as_str());
  assert!(buffer.chunks().count() > 1, "the text must be held in several pieces");
  let mut from = 0;
  for (start, _) in text.match_indices("needle çağ") {
    let found = next_occurrence(&buffer, "needle çağ", from).unwrap();
    assert_eq!(found.start, start);
    from = found.end;
  }
  assert_eq!(rope_search::rfind(&buffer, "needle", text.len()), text.rfind("needle"));
}
