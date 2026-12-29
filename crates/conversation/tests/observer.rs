//! The observer reports what was saved or deleted since its last look, asks the database only when something was written, takes in
//! the files of earlier versions and reads a conversation again after it could not be read.

use std::fs;
use ws_conversation::{remove, rows_read, save, Conversation, Observer};

/// A conversation with one message.
fn greeting() -> Conversation {
  let mut conversation = Conversation::new("/work".into(), "/work".into(), "claude");
  conversation.said("Hello");
  conversation
}

/// One test, since the count of rows read is shared by the whole test program.
#[test]
fn a_look_reports_each_save_once_and_reads_nothing_while_idle() {
  let folder = tempfile::tempdir().unwrap();
  let first = greeting();
  save(folder.path(), &first).unwrap();
  let mut observer = Observer::new(folder.path());
  assert!(observer.look().changed.is_empty(), "what was there at the start is not reported");

  let mut second = greeting();
  save(folder.path(), &second).unwrap();
  let changes = observer.look();
  assert_eq!(changes.changed.iter().map(|conversation| &conversation.id).collect::<Vec<_>>(), [&second.id]);

  // Once the files are settled, a look does not go to the database at all.
  observer.look();
  let read = rows_read();
  let changes = observer.look();
  assert!(changes.changed.is_empty() && changes.removed.is_empty());
  assert_eq!(rows_read(), read);

  second.said("Again");
  save(folder.path(), &second).unwrap();
  assert_eq!(observer.look().changed[0].items.len(), 2);

  remove(folder.path(), &first.id).unwrap();
  assert_eq!(observer.look().removed, std::slice::from_ref(&first.id));
  assert!(observer.look().removed.is_empty());

  // An earlier version writes a file of its own, which the change of the folder makes the next look take in.
  let old = greeting();
  fs::write(folder.path().join(format!("{}.json", old.id)), serde_json::to_vec(&old).unwrap()).unwrap();
  let changes = observer.look();
  assert_eq!(changes.changed.iter().map(|conversation| &conversation.id).collect::<Vec<_>>(), [&old.id]);
}
