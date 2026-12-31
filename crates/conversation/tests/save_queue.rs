//! Changes handed to a conversation's save queue while its disk is slow: handing over never waits, what waits is merged, and a
//! deleted conversation stays deleted.

use std::{sync::mpsc, thread, time::Duration};
use ws_conversation::{before_write, load, remove, save, Conversation, SaveQueue};

/// How long anything may take before the test counts as stuck.
const LIMIT: Duration = Duration::from_secs(60);

/// A conversation with `entries` messages.
fn conversation(entries: usize) -> Conversation {
  let mut conversation = Conversation::new("/work".into(), "/work".into(), "claude");
  for index in 0..entries {
    conversation.said(&format!("Message {index}"));
  }
  conversation
}

/// Drains on another thread and holds its first write until the returned sender is used. It returns once the write is under way.
fn drain_slowly(queue: &SaveQueue) -> (mpsc::Sender<()>, thread::JoinHandle<Result<usize, String>>) {
  let (started, writing) = mpsc::channel();
  let (release, released) = mpsc::channel();
  let queue = queue.clone();
  let drain = thread::spawn(move || {
    before_write(move || {
      started.send(()).unwrap();
      released.recv_timeout(LIMIT).unwrap();
    });
    queue.drain()
  });
  writing.recv_timeout(LIMIT).unwrap();
  (release, drain)
}

/// The saved form of a conversation, for comparing all of it.
fn document(conversation: &Conversation) -> serde_json::Value {
  serde_json::to_value(conversation).unwrap()
}

#[test]
fn changes_made_during_a_slow_write_are_merged_into_one() {
  let folder = tempfile::tempdir().unwrap();
  let queue = SaveQueue::default();
  let mut conversation = conversation(20);
  assert!(queue.push(folder.path(), &mut conversation));
  let (release, drain) = drain_slowly(&queue);

  // None of these asks for another drain, and none waits for the write that is held.
  conversation.said("Appended");
  assert!(!queue.push(folder.path(), &mut conversation));
  conversation.items.truncate(5);
  conversation.said("After the cut");
  assert!(!queue.push(folder.path(), &mut conversation));
  conversation.said("Last");
  conversation.title = "Renamed".into();
  assert!(!queue.push(folder.path(), &mut conversation));
  assert!(queue.busy());

  release.send(()).unwrap();
  assert_eq!(drain.join().unwrap(), Ok(2));
  assert!(!queue.busy());
  assert_eq!(document(&load(folder.path(), &conversation.id).unwrap()), document(&conversation));
}

#[test]
fn a_flush_writes_what_a_drain_has_not_taken_yet() {
  let folder = tempfile::tempdir().unwrap();
  let queue = SaveQueue::default();
  let mut conversation = conversation(3);
  queue.push(folder.path(), &mut conversation);
  assert_eq!(queue.flush(), Ok(true));
  assert_eq!(queue.flush(), Ok(false));
  assert_eq!(load(folder.path(), &conversation.id).unwrap().items.len(), 3);
}

#[test]
fn a_write_under_way_cannot_bring_back_a_deleted_conversation() {
  let folder = tempfile::tempdir().unwrap();
  let queue = SaveQueue::default();
  let mut conversation = conversation(3);
  queue.push(folder.path(), &mut conversation);
  let (release, drain) = drain_slowly(&queue);
  conversation.said("Waiting");
  queue.push(folder.path(), &mut conversation);

  queue.set_deleted(true);
  release.send(()).unwrap();
  queue.settle();
  remove(folder.path(), &conversation.id).unwrap();
  drain.join().unwrap().unwrap();
  queue.flush().unwrap();
  assert!(load(folder.path(), &conversation.id).is_none());

  // Allowed again, as after a delete that failed, everything is written, also what waited.
  queue.set_deleted(false);
  queue.push(folder.path(), &mut conversation);
  queue.flush().unwrap();
  assert_eq!(document(&load(folder.path(), &conversation.id).unwrap()), document(&conversation));
}

#[test]
fn a_failed_write_is_tried_again_by_the_next_flush() {
  let folder = tempfile::tempdir().unwrap();
  let blocked = folder.path().join("conversations");
  // A file where the folder should be makes every write fail.
  std::fs::write(&blocked, "").unwrap();
  let queue = SaveQueue::default();
  let mut conversation = conversation(3);
  queue.push(&blocked, &mut conversation);
  assert!(queue.drain().is_err());
  std::fs::remove_file(&blocked).unwrap();
  assert_eq!(queue.flush(), Ok(true));
  assert_eq!(load(&blocked, &conversation.id).unwrap().items.len(), 3);
}

#[test]
fn a_copy_of_the_conversation_is_taken_whole() {
  let folder = tempfile::tempdir().unwrap();
  let queue = SaveQueue::default();
  let mut first = conversation(3);
  queue.push(folder.path(), &mut first);
  queue.flush().unwrap();
  // Another app's copy takes the place of the one held here, with an early entry changed.
  let mut copy = first.clone();
  copy.items.clear();
  copy.said("Rewritten");
  save(folder.path(), &copy).unwrap();
  let mut replaced = load(folder.path(), &copy.id).unwrap();
  replaced.said("Added here");
  queue.push(folder.path(), &mut replaced);
  queue.flush().unwrap();
  assert_eq!(document(&load(folder.path(), &copy.id).unwrap()), document(&replaced));
}
