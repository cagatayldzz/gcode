//! The files a message names with `@`.

#[path = "../src/mentions.rs"]
mod mentions;

use mentions::mentions;

/// Plain and quoted paths are found, trailing punctuation is left off, and an address is not a mention.
#[test]
fn the_files_named_in_a_message_are_found() {
  assert_eq!(mentions("look at @src/lib.rs, and @\"shots/Screen Shot.png\" please"), ["src/lib.rs", "shots/Screen Shot.png"]);
  assert_eq!(mentions("@a.txt\n@b.txt."), ["a.txt", "b.txt"]);
  assert!(mentions("mail me@example.com or @ nobody").is_empty());
}
