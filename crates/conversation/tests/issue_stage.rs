//! The issue a conversation was started from follows the conversation's work.

use std::path::PathBuf;
use std::time::Duration;
use ws_conversation::{named_issues, Conversation, IssueOutcome, IssueRetry, IssueStage, WorkBranch, ISSUE_RETRY_DELAYS};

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

/// Takes the next stage as asked for and returns what is to be sent, the way the app does.
fn asked(conversation: &mut Conversation) -> Option<IssueStage> {
  if let Some(stage) = conversation.next_issue_stage() {
    conversation.want_issue_stage(stage);
  }
  conversation.pending_issue_stage()
}

#[test]
fn a_failed_request_is_not_recorded_and_is_sent_again_after_recovery() {
  let mut conversation = started();
  let mut retry = IssueRetry::default();
  assert_eq!(asked(&mut conversation), Some(IssueStage::InProgress));
  let unreached = IssueOutcome::Unreached(None);
  let next = retry.failed(IssueStage::InProgress, unreached);
  conversation.answer_issue_stage(IssueStage::InProgress, unreached);
  assert_eq!((next.retry_in, next.tell), (Some(ISSUE_RETRY_DELAYS[0]), true));
  assert_eq!((conversation.issue_sync.acknowledged, asked(&mut conversation)), (None, Some(IssueStage::InProgress)));
  // A change of the conversation does not ask again before the wait is over.
  assert!(!retry.may_send(IssueStage::InProgress));
  retry.release();
  assert!(retry.may_send(IssueStage::InProgress));
  conversation.answer_issue_stage(IssueStage::InProgress, IssueOutcome::Moved);
  assert_eq!((conversation.issue_sync.acknowledged, asked(&mut conversation)), (Some(IssueStage::InProgress), None));
}

#[test]
fn retries_are_bounded_told_once_and_woken_one_at_a_time() {
  let mut retry = IssueRetry::default();
  let fail = |retry: &mut IssueRetry| retry.failed(IssueStage::InReview, IssueOutcome::Unreached(None));
  let waits: Vec<_> = (0..=ISSUE_RETRY_DELAYS.len()).map(|_| fail(&mut retry)).collect();
  assert_eq!(waits.iter().filter(|next| next.tell).count(), 1);
  assert_eq!(waits.iter().filter_map(|next| next.retry_in).collect::<Vec<_>>(), ISSUE_RETRY_DELAYS);
  assert!(!retry.may_send(IssueStage::InReview));
  assert!(retry.wake() && retry.may_send(IssueStage::InReview));
  assert_eq!(fail(&mut retry).retry_in, None);
}

#[test]
fn a_wait_the_service_asked_for_holds_every_stage() {
  let mut retry = IssueRetry::default();
  let hour = Duration::from_secs(3600);
  assert_eq!(retry.failed(IssueStage::InProgress, IssueOutcome::Unreached(Some(hour))).retry_in, Some(hour));
  retry.renew();
  assert!(!retry.may_send(IssueStage::InReview));
}

#[test]
fn a_missing_account_keeps_the_stage_until_it_is_connected() {
  let mut conversation = started();
  let mut retry = IssueRetry::default();
  assert_eq!(asked(&mut conversation), Some(IssueStage::InProgress));
  let next = retry.failed(IssueStage::InProgress, IssueOutcome::NoAccount);
  conversation.answer_issue_stage(IssueStage::InProgress, IssueOutcome::NoAccount);
  assert_eq!((next.retry_in, next.tell), (None, true));
  assert_eq!((conversation.issue_sync.acknowledged, conversation.pending_issue_stage()), (None, Some(IssueStage::InProgress)));
  assert!(!retry.may_send(IssueStage::InProgress) && !retry.wake());
  retry.renew();
  assert!(retry.may_send(IssueStage::InProgress));
}

#[test]
fn a_stage_still_to_be_sent_survives_a_restart() {
  let mut conversation = started();
  asked(&mut conversation);
  let saved = serde_json::to_string(&conversation).unwrap();
  let read: Conversation = serde_json::from_str(&saved).unwrap();
  assert_eq!(read.pending_issue_stage(), Some(IssueStage::InProgress));
  // One saved before confirmations were kept is taken as sent.
  let old: Conversation = serde_json::from_str(r#"{"issue_stage":"InReview"}"#).unwrap();
  assert_eq!(old.pending_issue_stage(), None);
}

#[test]
fn a_newer_stage_chosen_while_a_request_is_on_its_way_is_sent_after_it() {
  let mut conversation = started();
  assert_eq!(asked(&mut conversation), Some(IssueStage::InProgress));
  (conversation.working, conversation.branch) = (false, branch(true, Some(3), false));
  assert_eq!(asked(&mut conversation), Some(IssueStage::InReview));
  conversation.answer_issue_stage(IssueStage::InProgress, IssueOutcome::Moved);
  assert_eq!(conversation.issue_sync.acknowledged, Some(IssueStage::InProgress));
  assert_eq!(conversation.pending_issue_stage(), Some(IssueStage::InReview));
}

#[test]
fn skipped_requests_are_not_recorded_as_moves() {
  for (outcome, waits) in [(IssueOutcome::NotApplicable, None), (IssueOutcome::Unmerged, Some(IssueStage::InProgress))] {
    let mut conversation = started();
    asked(&mut conversation);
    conversation.answer_issue_stage(IssueStage::InProgress, outcome);
    assert_eq!((conversation.issue_sync.acknowledged, conversation.pending_issue_stage()), (None, waits));
  }
  assert!(!IssueRetry::default().failed(IssueStage::Done, IssueOutcome::Unmerged).tell);
}
