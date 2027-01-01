//! The issues replies name as solved, and the state of their reports.

use std::collections::BTreeSet;

use ws_conversation::{solved_issues, Conversation, IssueReport, IssueStage, Item};

/// A transcript with one reply.
fn reply(text: &str) -> Vec<Item> {
  vec![Item::Reply { text: text.to_string(), at: 2 }]
}

#[test]
fn numbers_are_read_from_report_lines_only() {
  let items = reply("Claimed issues: #1, #2\n**Solved issues:** #2, #82 and #83 (already done).\n- Solved issues: #5");
  assert_eq!(solved_issues(&items), BTreeSet::from([2, 5, 82, 83]));
  for prose in [
    "Solved issues: none",
    "- `Solved issues: #2, #82` is the line it reads",
    "> Solved issues: #2",
    "```\nSolved issues: #2\n```",
    "Solved issues: #2 is not fixed yet",
    "I will write Solved issues: #2",
  ] {
    assert_eq!(solved_issues(&reply(prose)), BTreeSet::new(), "{prose}");
  }
  assert!(solved_issues(&[Item::User { text: "Solved issues: #9".to_string(), at: 1 }]).is_empty());
}

#[test]
fn a_failed_report_waits_for_a_retry_and_a_closed_one_stays() {
  let mut conversation = Conversation::default();
  conversation.solved.arm([2, 3], "abc", false);
  assert_eq!(conversation.solved.due(), [(2, "abc".to_string()), (3, "abc".to_string())]);
  conversation.solved.record(2, "abc".into(), None);
  conversation.solved.record(3, "abc".into(), Some("offline".into()));
  conversation.solved.arm([2, 3], "def", false);
  assert!(conversation.solved.due().is_empty(), "nothing is tried again by itself");
  conversation.solved.arm([2, 3], "def", true);
  assert_eq!(conversation.solved.due(), [(3, "def".to_string())]);
  assert_eq!(conversation.solved.reports[&2], IssueReport::Closed { commit: "abc".into() });
}

#[test]
fn the_issue_it_was_started_from_is_left_to_its_stages() {
  let mut conversation = Conversation::default();
  conversation.items.push(Item::User { text: "Issue #5: https://example.com/a/b/issues/5\nBroken".to_string(), at: 1 });
  let solved = BTreeSet::from([5, 6]);
  assert_eq!(conversation.unreported_issues(&solved), [5, 6]);
  conversation.issue_stage = Some(IssueStage::InProgress);
  assert_eq!(conversation.unreported_issues(&solved), [6]);
}

#[test]
fn reports_are_saved_with_the_conversation() {
  let folder = tempfile::tempdir().unwrap();
  let mut conversation = Conversation::new(folder.path().to_path_buf(), folder.path().to_path_buf(), "claude");
  conversation.items.push(Item::Reply { text: "Solved issues: #2".to_string(), at: 1 });
  conversation.solved.record(2, "abc".into(), Some("offline".into()));
  let saved = folder.path().join("conversations");
  ws_conversation::save(&saved, &conversation).unwrap();
  assert_eq!(ws_conversation::load_all(&saved)[0].solved, conversation.solved);
}

#[test]
fn only_a_report_that_did_not_get_through_is_retried_by_itself() {
  let mut conversation = Conversation::default();
  conversation.solved.arm([2, 3], "abc", false);
  conversation.solved.record_unreached(2, "abc".into(), "offline".into());
  conversation.solved.record(3, "abc".into(), Some("forbidden".into()));
  assert!(conversation.solved.retry_failed(false));
  assert_eq!(conversation.solved.due(), [(2, "abc".to_string())]);
  // Connecting the account anew also tries what the service had refused.
  assert!(conversation.solved.retry_failed(true));
  assert_eq!(conversation.solved.due(), [(2, "abc".to_string()), (3, "abc".to_string())]);
  assert!(!conversation.solved.retry_failed(true));
}

#[test]
fn a_report_that_did_not_get_through_is_retried_after_a_restart() {
  let folder = tempfile::tempdir().unwrap();
  let mut conversation = Conversation::new(folder.path().to_path_buf(), folder.path().to_path_buf(), "claude");
  conversation.items.push(Item::Reply { text: "Solved issues: #2".to_string(), at: 1 });
  conversation.solved.record_unreached(2, "abc".into(), "offline".into());
  let saved = folder.path().join("conversations");
  ws_conversation::save(&saved, &conversation).unwrap();
  let mut restored = ws_conversation::load_all(&saved).remove(0);
  assert!(restored.solved.retry_failed(false));
  assert_eq!(restored.solved.due(), [(2, "abc".to_string())]);
}
