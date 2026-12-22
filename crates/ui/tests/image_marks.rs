//! The marks that stand for the pictures of a message.

#[path = "../src/image_marks.rs"]
mod image_marks;

use image_marks::{insertion, removed, shifted};

/// A new mark is kept apart from the words around it.
#[test]
fn a_mark_is_typed_apart_from_the_words() {
  assert_eq!(insertion("", 1), "[Image #1] ");
  assert_eq!(insertion("look ", 2), "[Image #2] ");
  assert_eq!(insertion("look", 2), " [Image #2] ");
}

/// Taking a picture away drops its mark and renumbers the later ones; other brackets are left alone.
#[test]
fn removing_a_picture_renumbers_the_marks_after_it() {
  let text = "see [Image #1] and [Image #2] then [Image #3], not [Image #x]";
  assert_eq!(removed(text, 2), "see [Image #1] and then [Image #2], not [Image #x]");
  assert_eq!(shifted("[Image #1] [note]", 2), "[Image #3] [note]");
}
