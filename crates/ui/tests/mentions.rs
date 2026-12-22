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

/// A kept picture is a copy with the same bytes, still there after the original is removed, and two of the same name stay apart.
#[test]
fn a_kept_picture_outlives_its_original() {
  let temporary = tempfile::tempdir().unwrap();
  let original = temporary.path().join("Screenshot.png");
  std::fs::write(&original, b"pixels").unwrap();
  let folder = temporary.path().join("attachments");
  let first = mentions::keep_picture(&original, &folder).unwrap();
  let second = mentions::keep_picture(&original, &folder).unwrap();
  std::fs::remove_file(&original).unwrap();
  assert_ne!(first, second);
  assert_eq!(std::fs::read(&first).unwrap(), b"pixels");
  assert!(first.starts_with(&folder) && first.to_string_lossy().ends_with("Screenshot.png"));
}

/// A title shows a mentioned file by its name, also when the title was cut inside a quoted path.
#[test]
fn titles_name_mentioned_files_without_their_folders() {
  assert_eq!(mentions::readable_title("merge @\"/Users/a/Library/Application Support/App"), "merge @App");
  assert_eq!(mentions::readable_title("read @src/lib.rs, then @notes.md"), "read @lib.rs, then @notes.md");
}
