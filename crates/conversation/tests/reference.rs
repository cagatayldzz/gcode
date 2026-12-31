//! Naming another conversation by its id.

use std::path::Path;
use ws_conversation::{load_all, save, Added, Conversation, Event, LARGE_ADDITION};

/// The named conversation goes along; an unknown id and the conversation itself do not.
#[test]
fn a_named_conversation_is_sent_with_the_message() {
  let store = tempfile::tempdir().expect("store");
  let mut other = Conversation::new("/project".into(), "/project".into(), "claude");
  other.said("How do we release?");
  other.apply(Event::Reply("With a tag.".into()));
  save(store.path(), &other).expect("save");

  let message = format!("look at thread {}, and ae374152-b791-41b2-8901-98a5fbb72020", other.id);
  let (sent, added) = send(&mut asking(), &message, store.path());
  assert!(sent.starts_with(&message));
  assert!(sent.contains("User: How do we release?\n\nAssistant: With a tag."));
  assert_eq!(sent.matches("<referenced-thread").count(), 1);
  assert_eq!((added.threads, added.repeated), (1, 0));
  let own = other.id.clone();
  assert_eq!(other.compose_outgoing(&own, store.path()).0, own);
}

/// A session that has a referenced conversation is not sent it again until it changed, the session is new or its context shrank.
#[test]
fn a_referenced_conversation_is_not_repeated_to_a_session_that_has_it() {
  let store = tempfile::tempdir().expect("store");
  let mut other = saved(store.path(), "How do we release?");
  let mut conversation = asking();
  let message = format!("see {}", other.id);

  // A turn that failed does not count as given.
  conversation.apply(Event::Started { session: "one".into(), model: String::new() });
  send(&mut conversation, &message, store.path());
  finish(&mut conversation, Some("limit"));
  assert_eq!(send(&mut conversation, &message, store.path()).1.threads, 1);
  finish(&mut conversation, None);

  let (again, added) = send(&mut conversation, &message, store.path());
  assert!(!again.contains("How do we release?") && again.contains("Given earlier"), "{again}");
  assert_eq!((added.references, added.threads, added.repeated), (0, 0, 1));

  // The other conversation went on.
  other.apply(Event::Reply("With a tag.".into()));
  save(store.path(), &other).expect("save");
  assert!(send(&mut conversation, &message, store.path()).0.contains("With a tag."));
  finish(&mut conversation, None);

  conversation.apply(Event::Context(1_000));
  conversation.apply(Event::Context(200));
  assert_eq!(send(&mut conversation, &message, store.path()).1.threads, 1, "a compacted session is sent it again");
  finish(&mut conversation, None);

  conversation.forget_session();
  assert_eq!(send(&mut conversation, &message, store.path()).1.threads, 1);
}

/// Long conversations share one budget, keep their request and their end, and the user's own words are left whole.
#[test]
fn referenced_conversations_stay_within_their_budget() {
  let store = tempfile::tempdir().expect("store");
  let ids: Vec<String> = (0..4)
    .map(|at| {
      let mut other = saved(store.path(), &format!("request {at}"));
      other.apply(Event::Reply("x".repeat(100_000)));
      other.apply(Event::Reply(format!("outcome {at}")));
      save(store.path(), &other).expect("save");
      other.id
    })
    .collect();

  let paste = "y".repeat(200_000);
  let message = format!("{paste} {}", ids.join(" "));
  let mut conversation = asking();
  assert!(conversation.reference_size(&message, store.path()) > LARGE_ADDITION);
  let (sent, added) = send(&mut conversation, &message, store.path());
  assert!(sent.starts_with(&message));
  assert!(added.references < 47_000, "{}", added.references);
  assert_eq!((added.threads, added.left_out), (3, 1));
  assert!(sent.contains("request 0") && sent.contains("outcome 2") && sent.contains("characters left out"));
  assert_eq!(conversation.additions.values().next(), Some(&added));

  // One long conversation needs no asking.
  assert!(conversation.reference_size(&ids[3], store.path()) <= LARGE_ADDITION + 1_000);
}

/// A saved conversation with one message.
fn saved(store: &Path, message: &str) -> Conversation {
  let mut conversation = Conversation::new("/project".into(), "/project".into(), "claude");
  conversation.said(message);
  save(store, &conversation).expect("save");
  conversation
}

/// The conversation that names the others.
fn asking() -> Conversation {
  Conversation::new("/project".into(), "/project".into(), "claude")
}

/// What is sent for one message of the user.
fn send(conversation: &mut Conversation, message: &str, store: &Path) -> (String, Added) {
  conversation.said(message);
  conversation.compose_outgoing(message, store)
}

/// Ends the running turn.
fn finish(conversation: &mut Conversation, error: Option<&str>) {
  conversation.apply(Event::Finished { milliseconds: 1, window: None, error: error.map(Into::into), cost: None });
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
