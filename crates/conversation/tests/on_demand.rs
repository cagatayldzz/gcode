//! A listed conversation reads its history when something looks at it: what lists ask needs none of it, a change of a field
//! writes none of it, and history is let go of only once it is saved.

use std::path::Path;
use ws_conversation::{load, load_listing, remove, rows_read, save, Conversation, Event, Item, SaveQueue, Status};

/// A saved conversation started from an issue, with a written file, a solved issue and a long history.
fn saved(folder: &Path) -> Conversation {
  let mut conversation = Conversation::new("/work".into(), "/work".into(), "claude");
  conversation.said("Work on this issue.\n\nIssue #7: https://example.com/owner/name/issues/7\nThe title");
  for turn in 0..20 {
    let id = format!("tool-{turn}");
    conversation.apply(Event::Tool { id: id.clone(), name: "Write".into(), summary: "src/a.rs".into() });
    conversation.apply(Event::Output { id, text: String::new(), failed: false });
    conversation.apply(Event::Reply("A long answer.".repeat(50)));
  }
  conversation.apply(Event::Reply("Solved issues: #7".into()));
  conversation.working = false;
  save(folder, &conversation).unwrap();
  conversation
}

/// The only listed conversation of `folder`.
fn listed(folder: &Path) -> Conversation {
  let (mut found, unreadable) = load_listing(folder);
  assert_eq!(unreadable, []);
  assert_eq!(found.len(), 1);
  found.remove(0)
}

/// Every test here counts the rows read by the whole process, so one of them runs at a time.
static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn a_listed_conversation_answers_lists_without_its_history() {
  let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
  let folder = tempfile::tempdir().unwrap();
  let whole = saved(folder.path());
  // The first listing makes the digest.
  listed(folder.path());

  let before = rows_read();
  let conversation = listed(folder.path());
  // The revisions and the fields; none of the entries.
  assert_eq!(rows_read() - before, 2);
  assert_eq!(conversation.items.len(), whole.items.len());
  assert_eq!(conversation.board_status(), whole.board_status());
  assert_ne!(conversation.board_status(), Status::Draft);
  assert_eq!(conversation.started(), whole.started());
  assert_eq!(conversation.named_issue(), Some(7));
  assert_eq!(conversation.items.last(), whole.items.last());
  assert_eq!(conversation.written_files(), whole.written_files());
  assert_eq!(conversation.items.solved().into_iter().collect::<Vec<_>>(), [7]);
  assert!(!conversation.items.is_loaded());
  assert_eq!(rows_read() - before, 2);

  assert_eq!(*conversation.items, *whole.items);
  assert!(conversation.items.is_loaded());
}

#[test]
fn a_change_of_a_field_neither_reads_nor_replaces_the_history() {
  let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
  let folder = tempfile::tempdir().unwrap();
  let whole = saved(folder.path());
  listed(folder.path());

  let mut conversation = listed(folder.path());
  conversation.pinned = true;
  save(folder.path(), &conversation).unwrap();
  let queue = SaveQueue::default();
  conversation.title = "Renamed".into();
  queue.push(folder.path(), &mut conversation);
  queue.flush().unwrap();
  assert!(!conversation.items.is_loaded());

  let read = load(folder.path(), &conversation.id).unwrap();
  assert_eq!((read.pinned, read.title.as_str()), (true, "Renamed"));
  assert_eq!(*read.items, *whole.items);
  // The digest follows such a save, so the next listing still reads no entry.
  let before = rows_read();
  listed(folder.path());
  assert_eq!(rows_read() - before, 2);
}

#[test]
fn a_change_of_the_history_reads_it_first() {
  let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
  let folder = tempfile::tempdir().unwrap();
  let whole = saved(folder.path());
  listed(folder.path());

  let mut conversation = listed(folder.path());
  conversation.said("One more");
  save(folder.path(), &conversation).unwrap();
  let read = load(folder.path(), &conversation.id).unwrap();
  assert_eq!(read.items.len(), whole.items.len() + 1);
  assert_eq!(read.items[..whole.items.len()], *whole.items);
  // The digest is stale now and is made anew.
  assert_eq!(listed(folder.path()).items.len(), read.items.len());
}

#[test]
fn history_is_let_go_of_only_once_it_is_saved() {
  let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
  let folder = tempfile::tempdir().unwrap();
  let mut conversation = saved(folder.path());
  let queue = SaveQueue::default();
  // Never handed to the queue.
  assert!(!queue.release(folder.path(), &mut conversation));
  queue.push(folder.path(), &mut conversation);
  assert!(!queue.release(folder.path(), &mut conversation), "the write still waits");
  queue.flush().unwrap();

  // Shortened since: no length tells that apart from what was written.
  let mut shortened = conversation.clone();
  shortened.items.truncate(2);
  assert!(!queue.release(folder.path(), &mut shortened));

  let entries = conversation.items.len();
  assert!(queue.release(folder.path(), &mut conversation));
  assert!(!conversation.items.is_loaded());
  assert_eq!(conversation.items.len(), entries);
  assert!(matches!(conversation.items[0], Item::User { .. }));
}

#[test]
fn a_history_that_cannot_be_read_is_never_written_over() {
  let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
  let folder = tempfile::tempdir().unwrap();
  saved(folder.path());
  listed(folder.path());
  let mut conversation = listed(folder.path());
  remove(folder.path(), &conversation.id).unwrap();

  conversation.said("Too late");
  assert!(save(folder.path(), &conversation).is_err());
  assert!(load(folder.path(), &conversation.id).is_none());
}
