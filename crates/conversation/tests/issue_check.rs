//! A push of the base has the assistant verify the issue of a conversation, and only a clear yes finishes it.

use std::path::PathBuf;
use ws_conversation::{Conversation, IssueStage, Item};

/// A finished conversation about an issue that needed no change, whose base was seen at `one`.
fn finished() -> Conversation {
  let mut conversation = Conversation::new(PathBuf::from("/project"), PathBuf::from("/project"), "assistant");
  conversation.said("Work on this issue.\n\nIssue #7: https://example.com/owner/name/issues/7");
  (conversation.working, conversation.issue_stage) = (false, Some(IssueStage::InProgress));
  assert!(!conversation.issue_check_due("one"));
  conversation
}

/// Asks about `tip` and answers with `reply`.
fn answered(conversation: &mut Conversation, tip: &str, reply: &str) {
  conversation.ask_issue_check(tip);
  conversation.said("Check it.");
  // Nothing is read while the turn runs.
  assert!(!conversation.answer_issue_check());
  conversation.items.push(Item::Reply { text: reply.into(), at: 1 });
  conversation.working = false;
  assert!(conversation.answer_issue_check());
}

#[test]
fn a_push_is_asked_about_and_a_yes_finishes_the_issue() {
  let mut conversation = finished();
  assert!(!conversation.issue_check_due("one"));
  assert!(conversation.issue_check_due("two"));
  answered(&mut conversation, "two", "It is there.\n\n**Verdict: resolved**");
  assert_eq!(conversation.issue_check.resolved.as_deref(), Some("two"));
  assert_eq!(conversation.next_issue_stage(), Some(IssueStage::Done));
}

#[test]
fn a_no_is_asked_again_only_after_more_talk() {
  let mut conversation = finished();
  answered(&mut conversation, "two", "Half of it is missing.\nVerdict: open");
  assert_eq!(conversation.next_issue_stage(), None);
  // Another push alone changes nothing.
  assert!(!conversation.issue_check_due("three"));
  conversation.said("Finish it.");
  conversation.working = false;
  assert!(conversation.issue_check_due("three"));
}

#[test]
fn uncommitted_work_is_not_asked_about() {
  let mut conversation = finished();
  conversation.changed = true;
  assert!(!conversation.issue_check_due("two"));
  conversation.changed = false;
  assert!(conversation.issue_check_due("two"));
}
