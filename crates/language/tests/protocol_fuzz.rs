//! Generated input for what the client takes from a language server: protocol frames, file addresses and text edits.

use lsp_types::{Position, Range, TextEdit};
use proptest::prelude::*;
use std::io::{BufReader, Cursor};
use ws_language::{apply_text_edits, file_path, file_uri, read_frame};

proptest! {
  /// Any bytes are read without a panic, and no frame is larger than what arrived.
  #[test]
  fn arbitrary_bytes_never_break_framing(bytes in prop::collection::vec(any::<u8>(), 0..2048)) {
    let mut input = BufReader::new(Cursor::new(&bytes));
    while let Some(body) = read_frame(&mut input) {
      prop_assert!(!body.is_empty() && body.len() <= bytes.len());
    }
  }

  /// A header that claims any length is either read completely or refused.
  #[test]
  fn a_claimed_length_is_honoured_or_refused(length in any::<u64>(), body in prop::collection::vec(any::<u8>(), 0..64)) {
    let mut frame = format!("Content-Length: {length}\r\n\r\n").into_bytes();
    frame.extend(&body);
    let read = read_frame(&mut BufReader::new(Cursor::new(frame)));
    match read {
      Some(read) => prop_assert_eq!(read.len() as u64, length),
      None => prop_assert!(length == 0 || length > body.len() as u64),
    }
  }

  /// Every path comes back from its address, and any address is read without a panic.
  #[test]
  fn addresses_round_trip(path in "/[^\\x00]{0,60}", other in "\\PC{0,60}") {
    prop_assert_eq!(file_path(&file_uri(path.as_ref())), Some(path.into()));
    let _ = file_path(&format!("file://{other}"));
  }

  /// Edits with any positions are applied or refused, never a panic and never text cut inside a character.
  #[test]
  fn edits_with_any_positions_are_safe(
    text in "[a-zé😀\r\n ]{0,80}",
    edits in prop::collection::vec((0u32..12, 0u32..40, 0u32..12, 0u32..40, "[a-z]{0,4}"), 0..6),
  ) {
    let edits: Vec<TextEdit> = edits
      .into_iter()
      .map(|(line, character, end_line, end_character, new_text)| TextEdit {
        range: Range::new(Position::new(line, character), Position::new(end_line, end_character)),
        new_text,
      })
      .collect();
    let _ = apply_text_edits(&text, &edits);
  }
}
