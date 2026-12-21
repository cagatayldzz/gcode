//! The characters behind the window of a new conversation.

#[path = "../src/backdrop.rs"]
mod backdrop;

use backdrop::backdrop;

/// Every line has the asked width, and far from the corner there are only dots.
#[test]
fn the_field_ripples_in_one_corner_only() {
  let lines = backdrop(120, 40);
  assert_eq!(lines.len(), 40);
  assert!(lines.iter().all(|line| line.chars().count() == 240));
  assert!(lines[..8].iter().any(|line| line.contains(['#', '*', '+', '='])), "the corner ripples");
  assert!(lines[39].chars().all(|mark| mark == '·' || mark == ' '));
}
