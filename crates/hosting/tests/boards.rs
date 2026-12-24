//! Checks how answers about GitHub Projects are read.

use serde_json::json;
use ws_hosting::{parse_boards, ErrorKind};

#[test]
fn repository_and_issue_answers_are_read() {
  let answer = json!({"data": {"repository": {"projectsV2": {"nodes": [
    {"number": 1, "title": "Roadmap", "url": "https://example.com/1", "closed": false, "shortDescription": null},
    null
  ]}}}});
  let boards = parse_boards(&answer, false).unwrap();
  assert_eq!(boards.len(), 1);
  assert_eq!((boards[0].title.as_str(), boards[0].description.as_str()), ("Roadmap", ""));
  let answer = json!({"data": {"repository": {"issue": {"projectItems": {"nodes": [
    {"project": {"number": 2, "title": "Sprint", "url": "u", "closed": true}, "fieldValueByName": {"name": "Done"}}
  ]}}}}});
  let boards = parse_boards(&answer, true).unwrap();
  assert_eq!((boards[0].status.as_str(), boards[0].closed), ("Done", true));
}

#[test]
fn a_missing_permission_is_told_apart_and_explained() {
  let answer = json!({"errors": [{"type": "INSUFFICIENT_SCOPES", "message": "needs read:project"}]});
  let error = parse_boards(&answer, false).unwrap_err();
  assert_eq!(error.kind, ErrorKind::Permission);
  assert!(error.message.contains("read:project"));
  let other = parse_boards(&json!({"errors": [{"message": "boom"}]}), false).unwrap_err();
  assert_eq!((other.kind, other.message.as_str()), (ErrorKind::Other, "boom"));
}
