//! The read marks of the inbox.

use ws_storage::InboxRead;

#[test]
fn what_a_repository_held_at_first_is_read_and_later_changes_are_not() {
  let mut read = InboxRead::default();
  assert!(read.meet("owner/name", [("a", "1")].into_iter()));
  assert!(!read.unread("a", "1"));
  assert!(read.unread("a", "2"));
  assert!(read.unread("b", "1"));
  // Listing it again marks nothing.
  assert!(!read.meet("owner/name", [("b", "1")].into_iter()));
  assert!(read.unread("b", "1"));
  assert!(read.mark("b", "1"));
  assert!(!read.mark("b", "1"));
}

#[test]
fn the_marks_come_back_from_their_file() {
  let folder = tempfile::tempdir().unwrap();
  let file = folder.path().join("inbox.json");
  assert_eq!(InboxRead::load(&file), InboxRead::default());
  let mut read = InboxRead::default();
  read.meet("owner/name", [("a", "1")].into_iter());
  read.save(&file).unwrap();
  assert_eq!(InboxRead::load(&file), read);
}
