//! Which items the inbox lists, and the message an item starts a conversation with.

use ws_tracker::{Issue, Pull};
use ws_ui::inbox_filter::{task_text, Filter, ItemState, Since, Subject};

/// An open issue.
fn issue() -> Issue {
  Issue { number: 7, title: "A crash".into(), url: "https://example.com/o/n/issues/7".into(), open: true, ..Issue::default() }
}

/// What the filter is asked about `issue`, changed two days ago.
fn subject(issue: &Issue) -> Subject<'_> {
  Subject { issue, project: "name", me: "me", age: Some(2 * 24 * 60 * 60) }
}

#[test]
fn the_choices_of_the_menu_narrow_the_list() {
  let issue = issue();
  let mut filter = Filter::default();
  assert!(filter.matches(&subject(&issue), "crash"));
  assert!(!filter.matches(&subject(&issue), "absent"));
  filter.since = Since::Day;
  assert!(!filter.matches(&subject(&issue), ""));
  filter.since = Since::Week;
  assert!(filter.matches(&subject(&issue), ""));
  filter.assigned_to_me = true;
  assert!(!filter.matches(&subject(&issue), ""));
  filter.assigned_to_me = false;
  filter.toggle_project("other");
  assert!(!filter.matches(&subject(&issue), ""));
  filter.toggle_project("other");
  filter.issues = false;
  assert!(!filter.matches(&subject(&issue), ""));
}

#[test]
fn a_merged_pull_request_is_listed_only_when_asked_for() {
  let merged = Issue { open: false, pull: Some(Pull { merged: true, ..Pull::default() }), ..issue() };
  let mut filter = Filter::default();
  assert_eq!(ItemState::of(&merged), ItemState::Merged);
  assert!(!filter.wants_closed() && !filter.matches(&subject(&merged), ""));
  filter.toggle_state(ItemState::Merged);
  assert!(filter.wants_closed() && filter.matches(&subject(&merged), ""));
}

#[test]
fn an_issue_starts_a_conversation_that_is_linked_to_it() {
  let text = task_text(&issue());
  let named = ws_conversation::named_issues(&text).next().unwrap();
  assert_eq!((named.number, named.title), (7, "A crash"));
}
