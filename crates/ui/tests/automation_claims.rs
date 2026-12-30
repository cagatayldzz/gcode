//! The issues a run of an automation is told to leave alone, and how it names its own.

use std::collections::BTreeSet;

use ws_conversation::Item;
use ws_ui::automation_claims::{
  claimed_issues, given_title, group_prompt, held_issues, issue_groups, prompt_with_claims, run_issues, started_from_issues, IssueGroup,
};

#[test]
fn claims_are_read_from_replies_and_not_from_the_note_that_asks_for_them() {
  let items = [
    Item::User { text: prompt_with_claims("Fix issues.", &BTreeSet::new()), at: 1 },
    Item::Reply { text: "Open: #1, #2, #3.\n\n**Claimed issues:** #2, #3".to_string(), at: 2 },
    Item::Reply { text: "- claimed issues: #7".to_string(), at: 3 },
  ];
  assert_eq!(claimed_issues(&items).collect::<Vec<_>>(), [2, 3, 7]);
}

#[test]
fn a_run_is_told_which_issues_are_taken() {
  let prompt = prompt_with_claims("Fix issues.", &BTreeSet::from([9, 4]));
  assert!(prompt.starts_with("Fix issues.\n\n"));
  assert!(prompt.contains("taken by other conversations: #4, #9."));
}

#[test]
fn a_conversation_started_from_an_issue_holds_it() {
  let items = [Item::User { text: "Work on this issue.\n\nIssue #5: https://example.com/a/b/issues/5\nBroken".to_string(), at: 1 }];
  assert_eq!(started_from_issues(&items).collect::<Vec<_>>(), [5]);
}

#[test]
fn a_run_is_named_by_the_latest_title_of_its_replies() {
  let mut items = vec![Item::User { text: prompt_with_claims("Fix issues.", &BTreeSet::new()), at: 1 }];
  assert_eq!(given_title(&items), None);
  items.push(Item::Reply { text: "**Title:** Fix the login redirect.\nClaimed issues: #2".to_string(), at: 2 });
  assert_eq!(given_title(&items).as_deref(), Some("Fix the login redirect"));
  items.push(Item::Reply { text: "title: #2 and the logout too".to_string(), at: 3 });
  assert_eq!(given_title(&items).as_deref(), Some("#2 and the logout too"));
}

#[test]
fn a_run_tells_its_solved_issues_from_the_others_it_took() {
  let mut items = vec![Item::User { text: prompt_with_claims("Fix issues.", &BTreeSet::new()), at: 1 }];
  assert_eq!(run_issues(&items), Default::default());
  items.push(Item::Reply { text: "Claimed issues: #9, #10, #18".to_string(), at: 2 });
  assert_eq!(run_issues(&items), (BTreeSet::new(), BTreeSet::from([9, 10, 18])));
  items.push(Item::Reply { text: "**Solved issues:** #9, #10".to_string(), at: 3 });
  assert_eq!(run_issues(&items), (BTreeSet::from([9, 10]), BTreeSet::from([18])));
}

#[test]
fn a_solved_issue_is_held_even_without_a_claim() {
  let items = [Item::Reply { text: "Claimed issues: #2\nSolved issues: #3, #4".to_string(), at: 1 }];
  assert_eq!(held_issues(&items), BTreeSet::from([2, 3, 4]));
}

#[test]
fn groups_are_read_from_the_latest_answer_and_held_to_the_limits() {
  let reply = "Issue group: #1, #2, #3, #4, #5, #6 — Many\n**Issue group:** #7\nIssue group: #8 - Eight\nIssue group: #9 — Nine\nIssue group: #10 — Ten\nIssue group: #11 — Eleven";
  let mut items = vec![Item::User { text: prompt_with_claims("Fix issues.", &BTreeSet::new()), at: 1 }];
  assert!(issue_groups(&items).is_empty());
  items.push(Item::Reply { text: reply.to_string(), at: 2 });
  let group = |numbers: &[u64], title: &str| IssueGroup { numbers: numbers.to_vec(), title: title.to_string() };
  assert_eq!(
    issue_groups(&items),
    [group(&[1, 2, 3, 4, 5], "Many"), group(&[7], "#7"), group(&[8], "Eight"), group(&[9], "Nine"), group(&[10], "Ten")]
  );
  items.push(Item::User { text: "Thanks".to_string(), at: 3 });
  assert!(issue_groups(&items).is_empty());
}

#[test]
fn a_group_conversation_holds_its_issues_from_the_start() {
  let mut items = vec![Item::User { text: group_prompt(&[2, 3], "Fix two"), at: 1 }];
  assert_eq!(held_issues(&items), BTreeSet::from([2, 3]));
  assert_eq!(run_issues(&items), (BTreeSet::new(), BTreeSet::from([2, 3])));
  items.push(Item::Reply { text: "Solved issues: #2".to_string(), at: 2 });
  assert_eq!(run_issues(&items), (BTreeSet::from([2]), BTreeSet::from([3])));
}
