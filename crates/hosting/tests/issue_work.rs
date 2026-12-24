//! Checks the words GitHub is told about the work on an issue.

use ws_hosting::IssueStatus;

#[test]
fn statuses_are_named_as_github_names_them() {
  let names = [IssueStatus::InProgress, IssueStatus::InReview, IssueStatus::Done].map(IssueStatus::name);
  assert_eq!(names, ["In progress", "In review", "Done"]);
}
