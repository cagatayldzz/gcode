//! The issue a conversation was started from follows the conversation's work.

use std::path::PathBuf;
use ws_conversation::{named_issues, Conversation, IssueStage, WorkBranch};

/// A conversation whose first message names an issue and whose turn is at work.
fn started() -> Conversation {
  let mut conversation = Conversation::new(PathBuf::from("/project"), PathBuf::from("/project"), "assistant");
  conversation.said("Work on this issue.\n\nIssue #7: https://example.com/owner/name/issues/7");
  conversation
}

/// Takes the next stage as reported, the way the app does.
fn reported(conversation: &mut Conversation) -> Option<IssueStage> {
  let next = conversation.next_issue_stage();
  conversation.issue_stage = next.or(conversation.issue_stage);
  next
}

/// A branch of the work, as far along as said.
fn branch(pushed: bool, pull_request: Option<u64>, merged: bool) -> Option<WorkBranch> {
  Some(WorkBranch { name: "work".into(), base: "main".into(), merged, pushed, pull_request, aside: false })
}

#[test]
fn an_issue_goes_from_progress_over_review_to_done_and_back_for_a_fix() {
  let mut conversation = started();
  assert_eq!(reported(&mut conversation), Some(IssueStage::InProgress));
  (conversation.working, conversation.changed) = (false, true);
  assert_eq!(reported(&mut conversation), None);
  (conversation.changed, conversation.branch) = (false, branch(true, Some(3), false));
  assert_eq!(reported(&mut conversation), Some(IssueStage::InReview));
  conversation.changed = true;
  assert_eq!(reported(&mut conversation), Some(IssueStage::InProgress));
  conversation.changed = false;
  assert_eq!(reported(&mut conversation), Some(IssueStage::InReview));
  conversation.branch = branch(true, Some(3), true);
  // Without a commit that reached the base there is nothing that finished the issue.
  assert_eq!(reported(&mut conversation), None);
  conversation.delivered = Some("abc".into());
  assert_eq!(reported(&mut conversation), Some(IssueStage::Done));
  // A question about finished work does not reopen the issue.
  conversation.working = true;
  assert_eq!(reported(&mut conversation), None);
}

#[test]
fn discarded_work_does_not_finish_the_issue() {
  let mut conversation = started();
  assert_eq!(reported(&mut conversation), Some(IssueStage::InProgress));
  conversation.working = false;
  conversation.branch = branch(true, Some(3), false);
  conversation.discard("Discarded.".into(), false);
  assert_eq!(reported(&mut conversation), None);
}

#[test]
fn only_a_turn_at_work_on_a_named_issue_starts_the_tracking() {
  let mut finished = started();
  (finished.working, finished.branch) = (false, branch(true, Some(3), true));
  assert_eq!(finished.next_issue_stage(), None);
  let mut plain = Conversation::new(PathBuf::from("/project"), PathBuf::from("/project"), "assistant");
  plain.said("Hello");
  assert_eq!(plain.next_issue_stage(), None);
}

#[test]
fn a_commit_pushed_without_a_pull_request_finishes_the_issue() {
  let mut conversation = started();
  assert_eq!(reported(&mut conversation), Some(IssueStage::InProgress));
  (conversation.working, conversation.coded, conversation.delivered) = (false, true, Some("abc".into()));
  assert_eq!(reported(&mut conversation), Some(IssueStage::Done));
}

#[test]
fn a_message_names_its_issue_with_address_and_title() {
  let message = "Work on this issue.\n\nIssue #7: https://example.com/owner/name/issues/7\nA title";
  let found: Vec<_> = named_issues(message).map(|issue| (issue.number, issue.address, issue.title)).collect();
  assert_eq!(found, [(7, "https://example.com/owner/name/issues/7", "A title")]);
  assert_eq!(named_issues("Pull request #7: https://example.com/7").next(), None);
}

// The inbox finds the conversation of an item by the address its first message names, for issues and pull requests alike.
#[test]
fn a_conversation_is_linked_to_what_its_first_message_names() {
  let said = |text: &str| ws_conversation::Item::User { text: text.to_string(), at: 0 };
  let items =
    [said("Review this pull request.\n\nPull request #7: https://example.com/o/n/pull/7\nA fix"), said("Issue #8: https://example.com/o/n/issues/8")];
  let linked: Vec<_> = ws_conversation::linked_addresses(&items).collect();
  assert_eq!(linked, ["https://example.com/o/n/pull/7"]);
  assert_eq!(ws_conversation::linked_addresses(&[said("See https://example.com/o/n/issues/7")]).next(), None);
}

/// Conversations started from items are told apart by number and title, not by the request they all begin with.
#[test]
fn an_item_names_its_conversation() {
  let mut conversation = Conversation::default();
  conversation.said("Work on this issue.\n\nIssue #7: https://example.com/owner/name/issues/7\nA title");
  assert_eq!(conversation.title, "#7 A title");
  // One saved under the stock request is renamed when it is read.
  conversation.title = "Work on this issue.".into();
  conversation.name_after_item();
  assert_eq!(conversation.title, "#7 A title");

  let mut review = Conversation::default();
  review.said("Review this pull request.\n\nPull request #8: https://example.com/owner/name/pull/8\nAnother");
  assert_eq!(review.title, "#8 Another");

  // What the user wrote keeps its own first line.
  let mut written = Conversation::default();
  written.said("Look at this\n\nIssue #7: https://example.com/owner/name/issues/7\nA title");
  assert_eq!(written.title, "Look at this");
}
