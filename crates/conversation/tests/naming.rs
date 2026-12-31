//! Which conversations a model may be asked to name: none that already has a name of its own.

use ws_conversation::{Conversation, ISSUE_ASK};

/// A conversation that began with `message`.
fn begun(message: &str) -> Conversation {
  let mut conversation = Conversation::new("/project".into(), "/project".into(), "claude");
  conversation.said(message);
  conversation
}

#[test]
fn only_a_conversation_still_named_by_its_first_message_may_be_named() {
  assert!(begun("Fix the build\nplease").named_by_message());
  assert!(!Conversation::new("/project".into(), "/project".into(), "claude").named_by_message());

  let mut renamed = begun("Fix the build");
  renamed.title = "Build repair".into();
  assert!(!renamed.named_by_message());

  let mut automated = begun("Fix the build");
  automated.automation = "nightly".into();
  assert!(!automated.named_by_message());

  // Started about an item, also when the user wrote a request of their own in front of it.
  for first in [ISSUE_ASK, "Fix it the simple way"] {
    assert!(!begun(&format!("{first}\n\nIssue #7: https://example.com/o/r/issues/7\nThe build fails")).named_by_message());
  }
}
