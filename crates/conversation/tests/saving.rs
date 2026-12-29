//! A conversation saved again by the app that saved it last is written without reading its transcript back.

use ws_conversation::{load, remove, rows_read, save, Conversation};

/// One test, since the count of rows read is shared by the whole test program.
#[test]
fn saving_again_reads_no_entry_and_keeps_every_change() {
  let folder = tempfile::tempdir().unwrap();
  let mut conversation = Conversation::new("/work".into(), "/work".into(), "claude");
  for index in 0..50 {
    conversation.said(&format!("Message {index}"));
  }
  save(folder.path(), &conversation).unwrap();

  let read = rows_read();
  conversation.said("Appended");
  save(folder.path(), &conversation).unwrap();
  conversation.title = "Renamed".into();
  save(folder.path(), &conversation).unwrap();
  conversation.items.truncate(3);
  save(folder.path(), &conversation).unwrap();
  assert_eq!(rows_read(), read);

  let saved = load(folder.path(), &conversation.id).unwrap();
  assert_eq!((saved.items.len(), saved.title.as_str()), (3, "Renamed"));

  // Deleted and saved anew, every entry has to be written again.
  remove(folder.path(), &conversation.id).unwrap();
  save(folder.path(), &conversation).unwrap();
  assert_eq!(load(folder.path(), &conversation.id).unwrap().items.len(), 3);
}
