//! Very long sent messages are cut to a preview and drawn in pieces.

use ws_ui::long_text::{pieces, preview};

/// A message of ordinary length is shown as it is.
#[test]
fn a_short_message_is_not_cut() {
  assert_eq!(preview("one\ntwo"), None);
  assert_eq!(preview(&"line\n".repeat(30)[..149]), None);
}

/// A long log shows its first lines only.
#[test]
fn a_long_message_shows_its_first_lines() {
  let log: String = (0..500).map(|line| format!("line {line}\n")).collect();
  let start = preview(&log).unwrap();
  assert_eq!(start.lines().count(), 20);
  assert!(log.starts_with(start));
}

/// Text without line breaks is cut as well, between words and never inside a character.
#[test]
fn one_long_line_is_cut() {
  let words = "word ".repeat(2000);
  assert!(preview(&words).unwrap().ends_with("word"));
  let letters = "ğ".repeat(5000);
  assert!(preview(&letters).unwrap().len() <= 2000);
}

/// The pieces put back together are the message, with nothing lost or doubled.
#[test]
fn the_pieces_make_up_the_message() {
  // A sent message has no line break at its end.
  let log = (0..95).map(|line| format!("line {line}")).collect::<Vec<_>>().join("\n");
  let parts: Vec<_> = pieces(&log).into_iter().map(|range| &log[range]).collect();
  assert_eq!(parts.len(), 5);
  assert_eq!(parts.join("\n"), log);
  let letters = "ğ".repeat(5000);
  let joined: String = pieces(&letters).into_iter().map(|range| &letters[range]).collect();
  assert_eq!(joined, letters);
}
