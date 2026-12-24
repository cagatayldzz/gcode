//! The marks that stand for the attachments of a message.

#[path = "../src/attachment_marks.rs"]
mod attachment_marks;

use attachment_marks::{drop_unmarked, find, insertion, marked_among, removed, shifted, Kind};
use std::path::{Path, PathBuf};

/// A new mark is kept apart from the words around it and names what it stands for.
#[test]
fn a_mark_is_typed_apart_from_the_words() {
  assert_eq!(insertion("", Kind::Image, 1), "[Image #1] ");
  assert_eq!(insertion("look ", Kind::Video, 2), "[Video #2] ");
  assert_eq!(insertion("look", Kind::File, 2), " [File #2] ");
}

/// The kind follows the extension, whatever its case; a path without a known one is a file or a folder.
#[test]
fn the_kind_of_a_path_is_read() {
  assert_eq!(Kind::of(Path::new("a.PNG")), Kind::Image);
  assert_eq!(Kind::of(Path::new("Screen Recording.mov")), Kind::Video);
  assert_eq!(Kind::of(Path::new("notes.txt")), Kind::File);
  assert_eq!(Kind::of(&std::env::temp_dir()), Kind::Folder);
}

/// Marks of every kind are found with their places; other brackets are left alone.
#[test]
fn marks_are_found_in_a_text() {
  let text = "é [Video #2] and [Folder #10], not [Image #x], [note] or [File #0]";
  let found: Vec<_> = find(text).into_iter().map(|mark| (&text[mark.range], mark.kind, mark.number)).collect();
  assert_eq!(found, [("[Video #2]", Kind::Video, 2), ("[Folder #10]", Kind::Folder, 10)]);
}

/// Taking an attachment away drops its mark and renumbers the later ones of every kind.
#[test]
fn removing_an_attachment_renumbers_the_marks_after_it() {
  let text = "see [Image #1] and [Video #2] then [File #3], not [Image #x]";
  assert_eq!(removed(text, 2), "see [Image #1] and then [File #2], not [Image #x]");
  assert_eq!(shifted("[Video #1] [note]", 2), "[Video #3] [note]");
}

/// Deleting a mark takes its attachment away and renumbers the rest; one that never had a mark stays.
#[test]
fn deleting_a_mark_takes_its_attachment_away() {
  let paths = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
  let mut attachments = paths(&["a.png", "b.png", "c.png"]);
  let mut marked = marked_among("[Image #1] [Image #3]", &attachments);
  assert_eq!(drop_unmarked("[Image #1] [Image #3]", &mut attachments, &mut marked), None);
  assert_eq!(drop_unmarked("see [Image #3]", &mut attachments, &mut marked), Some("see [Image #2]".to_string()));
  assert_eq!(attachments, paths(&["b.png", "c.png"]));
  assert_eq!(drop_unmarked("see ", &mut attachments, &mut marked), Some("see ".to_string()));
  assert_eq!(attachments, paths(&["b.png"]));
}

// Drawing must not wait for the disk, and still has to learn what a path is.
#[test]
fn a_drawn_folder_is_recognized_after_the_disk_was_asked_elsewhere() {
  let folder = tempfile::tempdir().unwrap();
  // The first answer comes before the disk was asked.
  assert_eq!(Kind::drawn(folder.path()), Kind::File);
  let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
  while Kind::drawn(folder.path()) != Kind::Folder {
    assert!(std::time::Instant::now() < deadline, "the folder was never recognized");
    std::thread::sleep(std::time::Duration::from_millis(1));
  }
}
