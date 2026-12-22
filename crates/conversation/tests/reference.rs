//! Naming another conversation by its id.

use ws_conversation::{save, with_references, Conversation, Event};

/// The named conversation goes along; an unknown number and the conversation itself do not.
#[test]
fn a_named_conversation_is_sent_with_the_message() {
  let store = tempfile::tempdir().expect("store");
  let mut other = Conversation::new("/project".into(), "/project".into(), "claude");
  other.id = "1797921429411340000".into();
  other.said("How do we release?");
  other.apply(Event::Reply("With a tag.".into()));
  save(store.path(), &other).expect("save");

  let sent = with_references("look at thread 1797921429411340000 and 1234567890123456789", store.path(), "1");
  assert!(sent.starts_with("look at thread 1797921429411340000"));
  assert!(sent.contains("User: How do we release?\n\nAssistant: With a tag."));
  assert_eq!(sent.matches("<referenced-thread").count(), 1);
  assert_eq!(with_references("1797921429411340000", store.path(), "1797921429411340000"), "1797921429411340000");
}
