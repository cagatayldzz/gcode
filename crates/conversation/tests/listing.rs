//! Which changes another app can make to a conversation without its idle assistant having to start over.

use ws_conversation::Conversation;

/// A conversation with one message.
fn greeting() -> Conversation {
  let mut conversation = Conversation::new("/work".into(), "/work".into(), "claude");
  conversation.said("Hello");
  conversation
}

#[test]
fn a_new_title_or_place_in_the_list_leaves_the_session_as_it_is() {
  let before = greeting();
  let mut after = before.clone();
  after.title = "Renamed".into();
  (after.pinned, after.compact, after.archived, after.marked_done) = (true, true, true, true);
  assert!(before.differs_in_listing_only(&after));
}

#[test]
fn a_message_or_a_changed_setting_does_not() {
  let before = greeting();
  let mut said = before.clone();
  said.said("Again");
  assert!(!before.differs_in_listing_only(&said));

  let mut other_model = before.clone();
  other_model.model = Some("another".into());
  other_model.title = "Renamed".into();
  assert!(!before.differs_in_listing_only(&other_model));
}
