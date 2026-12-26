//! What is copied from one message box and pasted into another keeps its attachments.

use std::path::PathBuf;
use ws_ui::carried::{copied, received};

#[test]
fn attachments_and_long_pastes_come_along_with_new_numbers() {
  let folder = tempfile::tempdir().unwrap();
  let picture = folder.path().join("shot.png");
  std::fs::write(&picture, b"png").unwrap();
  let long = "line\n".repeat(20);
  let item = copied("see [Image #1] and [Pasted text #1 +20 lines]", std::slice::from_ref(&picture), std::slice::from_ref(&long)).unwrap();
  // Another program gets the words with the long paste written out.
  assert_eq!(item.text().unwrap(), format!("see [Image #1] and {long}"));
  let other = folder.path().join("other.png");
  let (mut attachments, mut pasted) = (vec![other.clone()], Vec::new());
  let words = received(&item, &mut attachments, &mut pasted).unwrap();
  assert_eq!(words, "see [Image #2] and [Pasted text #1 +20 lines]");
  assert_eq!(attachments, [other, picture]);
  assert_eq!(pasted, [long]);
}

#[test]
fn plain_words_are_left_to_the_field_and_a_lost_file_loses_its_mark() {
  assert!(copied("no marks here", &[], &[]).is_none());
  let gone = PathBuf::from("/nowhere/shot.png");
  let item = copied("[Image #1] look", &[gone], &[]).unwrap();
  let mut attachments = Vec::new();
  assert_eq!(received(&item, &mut attachments, &mut Vec::new()).unwrap(), "look");
  assert!(attachments.is_empty());
}
