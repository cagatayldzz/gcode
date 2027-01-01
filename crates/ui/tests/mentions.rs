//! The files a message names with `@`.

#[path = "../src/attachment_marks.rs"]
#[allow(dead_code)]
mod attachment_marks;
#[path = "../src/mentions.rs"]
mod mentions;
#[path = "../src/project_marks.rs"]
#[allow(dead_code)]
mod project_marks;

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
  let (pictures, words) = mentions::split_attachments("look @shots/a.png and @\"my shots/b one.jpg\" @src/lib.rs now", folder);
  assert_eq!(pictures, [folder.join("shots/a.png"), folder.join("my shots/b one.jpg")]);
  assert_eq!(words, "look and @src/lib.rs now");
  let (pictures, words) = mentions::split_attachments("@/tmp/shot.png", folder);
  assert_eq!(pictures, [std::path::PathBuf::from("/tmp/shot.png")]);
  assert_eq!(words, "");
}

/// The last paragraph of mentions is what was attached, of every kind and in the order of the marks; the words stay as written.
#[test]
fn attachments_of_every_kind_are_read_from_the_last_paragraph() {
  let folder = std::path::Path::new("/project");
  let (files, words) = mentions::split_attachments("see  [Video #1] and [File #2]\n\n@\"/tmp/a b.mov\" @notes.txt", folder);
  assert_eq!(files, [std::path::PathBuf::from("/tmp/a b.mov"), folder.join("notes.txt")]);
  assert_eq!(words, "see  [Video #1] and [File #2]");
  let (files, words) = mentions::split_attachments("two  spaces @src/lib.rs stay", folder);
  assert!(files.is_empty());
  assert_eq!(words, "two  spaces @src/lib.rs stay");
}

/// An earlier message named its videos among the words; they are taken out too, after the pictures that its marks number.
#[test]
fn videos_of_earlier_messages_are_split_from_the_text() {
  let folder = std::path::Path::new("/project");
  let text = "see [Image #1] now. @\"/tmp/Screen Recording.mov\" @a.png";
  let (files, words) = mentions::split_attachments(text, folder);
  assert_eq!(files, [folder.join("a.png"), std::path::PathBuf::from("/tmp/Screen Recording.mov")]);
  assert_eq!(words, "see [Image #1] now.");
}

/// A kept picture is a copy with the same bytes, still there after the original is removed, and two of the same name stay apart.
#[test]
fn a_kept_picture_outlives_its_original() {
  let temporary = tempfile::tempdir().unwrap();
  let original = temporary.path().join("Screenshot.png");
  std::fs::write(&original, b"pixels").unwrap();
  let folder = temporary.path().join("attachments");
  let first = mentions::keep_copy(&original, &folder).unwrap();
  let second = mentions::keep_copy(&original, &folder).unwrap();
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
