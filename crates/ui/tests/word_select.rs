//! Verifies that a Shift+click selection grows to whole words and leaves other clicks alone.

#[path = "../src/word_select.rs"]
mod word_select;

use gpui_kit::base::input::Rope;
use word_select::extend_to_word;

/// The text of the checks below: the words start at 0, 6, 12 and 18.
const TEXT: &str = "alpha beta-gamma delta";

/// A click in the middle of a later word includes the rest of that word.
#[test]
fn a_forward_click_in_the_middle_of_a_word_reaches_its_end() {
  // The selection runs from the start of "alpha" to the middle of "gamma".
  assert_eq!(extend_to_word(&Rope::from(TEXT), 0..13, false), Some(0..16));
}

/// A click at the start or the end of a word includes that word too.
#[test]
fn a_forward_click_at_either_edge_of_a_word_includes_it() {
  assert_eq!(extend_to_word(&Rope::from(TEXT), 0..6, false), Some(0..10));
  assert_eq!(extend_to_word(&Rope::from(TEXT), 0..16, false), None);
}

/// A click before the anchor grows to the start of the clicked word and keeps the other end.
#[test]
fn a_backward_click_in_the_middle_of_a_word_reaches_its_start() {
  // The anchor is the end of "delta"; the click landed inside "beta".
  assert_eq!(extend_to_word(&Rope::from(TEXT), 8..22, true), Some(6..22));
}

/// Whitespace, punctuation and empty selections keep the exact position.
#[test]
fn clicks_off_words_and_empty_selections_are_left_alone() {
  assert_eq!(extend_to_word(&Rope::from("one  two"), 0..4, false), None);
  assert_eq!(extend_to_word(&Rope::from("a. b"), 0..2, false), None);
  assert_eq!(extend_to_word(&Rope::from(TEXT), 3..3, false), None);
}

/// Words with accents count as words, whatever their size in bytes.
#[test]
fn non_ascii_words_are_whole_words() {
  assert_eq!(extend_to_word(&Rope::from("ab çağatay"), 0..6, false), Some(0..12));
}
