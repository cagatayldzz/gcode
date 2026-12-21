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

/// A sent message shows its pictures apart from the text, and the text keeps only what was typed.
#[test]
fn sent_pictures_are_split_from_the_text() {
  let folder = std::path::Path::new("/project");
  let (pictures, words) = mentions::split_pictures("look @shots/a.png and @\"my shots/b one.jpg\" @src/lib.rs now", folder);
  assert_eq!(pictures, [folder.join("shots/a.png"), folder.join("my shots/b one.jpg")]);
  assert_eq!(words, "look and @src/lib.rs now");
  let (pictures, words) = mentions::split_pictures("@/tmp/shot.png", folder);
  assert_eq!(pictures, [std::path::PathBuf::from("/tmp/shot.png")]);
  assert_eq!(words, "");
}
