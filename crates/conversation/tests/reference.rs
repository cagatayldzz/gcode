//! Naming another conversation by its id.

use ws_conversation::{load_all, save, with_references, Conversation, Event};

/// The named conversation goes along; an unknown id and the conversation itself do not.
#[test]
fn a_named_conversation_is_sent_with_the_message() {
  let store = tempfile::tempdir().expect("store");
  let mut other = Conversation::new("/project".into(), "/project".into(), "claude");
  other.said("How do we release?");
  other.apply(Event::Reply("With a tag.".into()));
  save(store.path(), &other).expect("save");

  let message = format!("look at thread {}, and ae374152-b791-41b2-8901-98a5fbb72020", other.id);
  let sent = with_references(&message, store.path(), "1");
  assert!(sent.starts_with(&message));
  assert!(sent.contains("User: How do we release?\n\nAssistant: With a tag."));
  assert_eq!(sent.matches("<referenced-thread").count(), 1);
  assert_eq!(with_references(&other.id, store.path(), &other.id), other.id);
}

/// A new conversation is named by a UUID, and one saved under the earlier run of digits is given one when it is read.
#[test]
fn conversations_are_named_by_uuids() {
  let shape = |id: &str| id.split('-').map(str::len).collect::<Vec<_>>();
  let mut old = Conversation::new("/project".into(), "/project".into(), "claude");
  assert_eq!(shape(&old.id), [8, 4, 4, 4, 12]);

  let store = tempfile::tempdir().expect("store");
  old.id = "1797921429411340000".into();
  old.said("Kept");
  save(store.path(), &old).expect("save");
  let loaded = load_all(store.path());
  assert_eq!(loaded.len(), 1);
  assert_eq!(shape(&loaded[0].id), [8, 4, 4, 4, 12]);
  assert_eq!(loaded[0].title, "Kept");
  assert!(!store.path().join("1797921429411340000.json").exists());
  assert_eq!(load_all(store.path())[0].id, loaded[0].id);
}
