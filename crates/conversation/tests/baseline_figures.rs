//! The figures the baseline measurement reads from this library: rows taken from the database and the depth of the event queue.

use ws_conversation::{event_queue, peak_queue_depth, rows_read, Conversation, Event};

/// Reading a saved conversation counts its row and one row for each entry.
#[test]
fn reading_a_conversation_counts_its_rows() {
  let folder = tempfile::tempdir().unwrap();
  let mut conversation = Conversation { id: "1".into(), ..Conversation::default() };
  conversation.said("Question");
  conversation.apply(Event::Reply("Answer".into()));
  ws_conversation::save(folder.path(), &conversation).unwrap();
  let before = rows_read();
  let loaded = ws_conversation::load_all(folder.path());
  assert_eq!(loaded.len(), 1);
  assert!(rows_read() - before >= 1 + loaded[0].items.len() as u64);
}

/// What waited in a queue is remembered after it was taken.
#[test]
fn the_deepest_queue_is_remembered() {
  let (sender, events) = event_queue(1024);
  sender.send(Event::Reply("one".into()));
  sender.send(Event::Reply("two".into()));
  drop(events);
  let (count, bytes) = peak_queue_depth();
  assert!(count >= 2);
  assert!(bytes >= 6);
}
