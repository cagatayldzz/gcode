//! Closing a solved issue against a stand-in for GitHub.

use std::sync::Mutex;

use serde_json::{json, Value};
use ws_tracker::{deliver, Requester, Service, Tracker};

/// One issue: whether it is open, its comments, the requests that changed it and whether closing it is refused.
#[derive(Default)]
struct Issue {
  open: bool,
  comments: Vec<String>,
  changes: Vec<String>,
  refuses_close: bool,
}

struct Fake(Mutex<Issue>);

impl Requester for Fake {
  /// Answers like GitHub for one issue.
  fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    let mut issue = self.0.lock().unwrap();
    if method != "GET" {
      issue.changes.push(method.to_string());
    }
    let body = body.unwrap_or_default();
    match method {
      "GET" if path.contains("/comments") => Ok(issue.comments.iter().map(|text| json!({"body": text})).collect()),
      "POST" => {
        issue.comments.push(body["body"].as_str().unwrap_or_default().to_string());
        Ok(json!({}))
      }
      "PATCH" if issue.refuses_close => Err("refused".into()),
      _ => {
        issue.open &= method != "PATCH";
        Ok(json!({"number": 2, "state": if issue.open { "open" } else { "closed" }}))
      }
    }
  }
}

/// Delivers `abc` to the issue, returning how it went.
fn run(fake: &Fake, comment_closed: bool) -> Result<(), String> {
  deliver(&Tracker::new(Service::GitHub, "/repos/o/r", fake), 2, Some(("Done in commit abc.", "abc")), comment_closed)
}

#[test]
fn a_repeat_after_a_refused_close_writes_no_second_comment() {
  let fake = Fake(Mutex::new(Issue { open: true, refuses_close: true, ..Default::default() }));
  assert_eq!(run(&fake, false), Err("refused".to_string()));
  fake.0.lock().unwrap().refuses_close = false;
  assert_eq!(run(&fake, false), Ok(()));
  assert_eq!(run(&fake, false), Ok(()));
  let issue = fake.0.lock().unwrap();
  assert!(!issue.open);
  assert_eq!(issue.comments, ["Done in commit abc."]);
  assert_eq!(issue.changes, ["POST", "PATCH", "PATCH"]);
}

#[test]
fn an_issue_closed_by_someone_else_is_only_commented_when_asked() {
  let fake = Fake(Mutex::new(Issue::default()));
  assert_eq!(run(&fake, false), Ok(()));
  assert!(fake.0.lock().unwrap().changes.is_empty());
  assert_eq!(run(&fake, true), Ok(()));
  assert_eq!(fake.0.lock().unwrap().changes, ["POST"]);
}
