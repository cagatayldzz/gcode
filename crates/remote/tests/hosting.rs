//! What a phone is told about pull requests and workflow runs, and what it may change, against a local double of GitHub. The
//! answers are compared with `fixtures/hosting.json`, which the mobile app's tests read too.

use serde_json::{json, Value};
use std::{
  io::{Read as _, Write as _},
  net::TcpListener,
  path::Path,
  sync::{Arc, Mutex},
  thread,
};
use ws_hosting::{failed_checks, review_status, Account, Connection, Outcome, Provider, RepoRef};
use ws_remote::{hosted, Method};

/// What the double holds, which a test changes to stand for others at work.
struct Service {
  /// The commit the pull request ends at.
  head: String,
  /// Which try of the workflow run is current.
  attempt: u64,
  /// Every request, as its method and path.
  requests: Vec<String>,
}

/// The answer of the double to one request.
fn route(service: &Service, method: &str, target: &str) -> (u16, String) {
  let path = target.split('?').next().unwrap_or(target).trim_start_matches("/api/v3/repos/octo/app/");
  let head = &service.head;
  let run = json!({ "id": 9, "name": "CI", "display_title": "Fix it", "status": "completed", "conclusion": "failure",
    "head_branch": "topic", "event": "push", "html_url": "https://example.test/runs/9", "run_attempt": service.attempt });
  let answer = match (method, path) {
    ("GET", "pulls/7") => json!({ "head": { "sha": head }, "mergeable": true, "mergeable_state": "unstable" }),
    ("GET", "pulls/7/reviews") => json!([{ "user": { "login": "ann" }, "state": "CHANGES_REQUESTED" }]),
    ("GET", path) if path == format!("commits/{head}/check-runs") => json!({ "check_runs": [
      { "name": "build", "status": "completed", "conclusion": "failure", "html_url": "https://example.test/build" },
      { "name": "lint", "status": "completed", "conclusion": "success" },
      { "name": "deploy", "status": "completed", "conclusion": "cancelled" },
      { "name": "test", "status": "in_progress", "conclusion": null },
    ] }),
    ("GET", path) if path == format!("commits/{head}/status") => {
      json!({ "total_count": 1, "statuses": [{ "context": "legacy", "state": "error" }] })
    }
    ("GET", "pulls/7/files") => json!([
      { "filename": "src/a.rs", "status": "modified", "patch": "@@ -1,2 +1,2 @@\n keep\n-old\n+new" },
      { "filename": "logo.png", "status": "added" },
    ]),
    ("GET", "pulls/7/comments") => json!([
      { "user": { "login": "ann" }, "path": "src/a.rs", "line": 2, "original_line": 2, "body": "Why?" },
      { "user": { "login": "bob" }, "path": "src/a.rs", "line": null, "original_line": 14, "body": "Rename this." },
    ]),
    ("POST", "pulls/7/reviews") => json!({}),
    ("GET", "actions/runs/9") => run,
    ("GET", "actions/runs/9/jobs") => json!({ "total_count": 2, "jobs": [
      { "id": 41, "name": "build", "status": "completed", "conclusion": "failure",
        "steps": [{ "name": "Compile", "status": "completed", "conclusion": "failure" }] },
      { "id": 42, "name": "lint", "status": "completed", "conclusion": "success", "steps": [] },
    ] }),
    ("GET", "actions/jobs/41/logs") => return (200, (1..=5000).map(|line| format!("line {line:05} of the log\n")).collect()),
    ("POST", "actions/jobs/41/rerun") => json!({}),
    ("PUT", "pulls/7/merge") => json!({ "merged": true }),
    _ => return (404, "{}".into()),
  };
  (200, answer.to_string())
}

/// Starts the double and connects to it.
fn serve() -> (Connection, Arc<Mutex<Service>>) {
  let service = Arc::new(Mutex::new(Service { head: "aaaaaaa1".into(), attempt: 1, requests: Vec::new() }));
  let listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let base = format!("http://{}", listener.local_addr().unwrap());
  let shared = service.clone();
  thread::spawn(move || {
    for stream in listener.incoming() {
      let Ok(mut stream) = stream else { break };
      let (mut data, mut buffer) = (Vec::new(), [0u8; 4096]);
      loop {
        let read = stream.read(&mut buffer).unwrap_or(0);
        data.extend_from_slice(&buffer[..read]);
        let text = String::from_utf8_lossy(&data);
        let complete = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
          let length = head.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(str::to_owned));
          body.len() >= length.and_then(|length| length.trim().parse().ok()).unwrap_or(0)
        });
        if complete || read == 0 {
          break;
        }
      }
      let text = String::from_utf8_lossy(&data);
      let mut first = text.lines().next().unwrap_or_default().split(' ');
      let (method, target) = (first.next().unwrap_or_default(), first.next().unwrap_or_default());
      let mut service = shared.lock().unwrap();
      service.requests.push(format!("{method} {}", target.split('?').next().unwrap_or(target)));
      let (status, body) = route(&service, method, target);
      let _ =
        write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    }
  });
  let account = Account { provider: Provider::GitHub, host: base, organization: None, username: "me".into(), issue: None };
  (Connection { account, token: "pat".into() }, service)
}

/// The repository the double serves.
fn repository() -> RepoRef {
  RepoRef { provider: Provider::GitHub, namespace: "octo".into(), name: "app".into(), project: None }
}

/// Answers a request line as the computer does.
fn ask(connection: &Connection, mut request: Value) -> Result<Value, String> {
  request["project"] = json!("/sample");
  let method: Method = serde_json::from_value(request).unwrap();
  hosted(&method, Path::new("/sample"), connection, &repository())
}

/// The answers both sides hold themselves against.
fn fixtures() -> Value {
  serde_json::from_str(include_str!("fixtures/hosting.json")).unwrap()
}

/// How many requests changed something.
fn posts(service: &Mutex<Service>) -> Vec<String> {
  service.lock().unwrap().requests.iter().filter(|request| request.starts_with("POST")).cloned().collect()
}

/// The phone is told what the desktop app reads: the same commit, verdicts and classification of every check.
#[test]
fn the_phone_and_the_desktop_agree_on_the_checks_and_reviews() {
  let (connection, _) = serve();
  let sent = ask(&connection, json!({ "method": "pull", "number": 7 })).unwrap();
  assert_eq!(sent, fixtures()["pull"]);

  let desktop = review_status(&connection, &repository(), 7).unwrap();
  assert_eq!((sent["head"].as_str(), sent["merge"].as_str()), (Some(desktop.head.as_str()), Some(desktop.merge.name())));
  let states: Vec<&str> = sent["checks"].as_array().unwrap().iter().map(|check| check["state"].as_str().unwrap()).collect();
  let expected: Vec<&str> = desktop.checks.iter().map(|check| Outcome::of(&check.status, check.conclusion.as_deref()).name()).collect();
  assert_eq!(states, expected);
  assert_eq!(states, ["failed", "passed", "incomplete", "pending", "failed"]);
  assert_eq!(failed_checks(&desktop.checks), ["build", "deploy", "legacy"]);
}

/// A review of a commit the pull request moved past is refused before anything is posted; after reading again it is sent.
#[test]
fn a_review_of_a_changed_head_is_refused() {
  let (connection, service) = serve();
  let read = ask(&connection, json!({ "method": "pull", "number": 7 })).unwrap();
  service.lock().unwrap().head = "bbbbbbb2".into();
  let mut review = json!({ "method": "pull_review", "number": 7, "head": read["head"], "verdict": "approve",
    "comments": [{ "path": "src/a.rs", "line": 2, "body": "Why?" }] });
  let refused = ask(&connection, review.clone()).unwrap_err();
  assert!(refused.contains("new commits"), "{refused}");
  assert_eq!(posts(&service), Vec::<String>::new());

  review["head"] = ask(&connection, json!({ "method": "pull", "number": 7 })).unwrap()["head"].clone();
  assert_eq!(review["head"], "bbbbbbb2");
  ask(&connection, review).unwrap();
  assert_eq!(posts(&service), ["POST /api/v3/repos/octo/app/pulls/7/reviews"]);
}

/// A comment the changes moved past has no line, and still says where it was written.
#[test]
fn outdated_comments_are_marked() {
  let (connection, _) = serve();
  let sent = ask(&connection, json!({ "method": "pull_diff", "number": 7 })).unwrap();
  assert_eq!(sent, fixtures()["pull_diff"]);
}

/// The failed job is told apart and started again, but not for an attempt that is no longer the current one.
#[test]
fn a_failed_job_is_rerun_for_the_attempt_that_was_confirmed() {
  let (connection, service) = serve();
  let jobs = ask(&connection, json!({ "method": "run_jobs", "run": 9 })).unwrap();
  assert_eq!(jobs, fixtures()["run_jobs"]);

  let rerun = json!({ "method": "rerun_run", "run": 9, "attempt": 1, "job": 41 });
  service.lock().unwrap().attempt = 2;
  assert!(ask(&connection, rerun.clone()).unwrap_err().contains("changed"));
  assert_eq!(posts(&service), Vec::<String>::new());

  service.lock().unwrap().attempt = 1;
  assert!(ask(&connection, json!({ "method": "rerun_run", "run": 9, "attempt": 1, "job": 99 })).is_err());
  ask(&connection, rerun).unwrap();
  assert_eq!(posts(&service), ["POST /api/v3/repos/octo/app/actions/jobs/41/rerun"]);
}

/// A merge is asked of the service once, under the number that was named.
#[test]
fn a_merge_names_the_pull_request() {
  let (connection, service) = serve();
  ask(&connection, json!({ "method": "merge_pull", "number": 7, "head": "aaaaaaa1" })).unwrap();
  let requests = service.lock().unwrap().requests.clone();
  assert_eq!(requests.iter().filter(|request| *request == "PUT /api/v3/repos/octo/app/pulls/7/merge").count(), 1);
}

/// A long log comes in pages of whole lines from its end, which join without a gap.
#[test]
fn a_log_is_paged_from_its_end() {
  let (connection, _) = serve();
  let mut pages = Vec::new();
  let mut before = Value::Null;
  loop {
    let page = ask(&connection, json!({ "method": "job_log", "job": 41, "before": before })).unwrap();
    pages.insert(0, page["text"].as_str().unwrap().to_owned());
    before = page["start"].clone();
    if before == 0 {
      break;
    }
  }
  assert!(pages.len() > 1);
  assert!(pages.iter().all(|page| page.starts_with("line ")));
  let whole = pages.concat();
  assert_eq!(whole.lines().count(), 5000);
  assert!(whole.lines().last().unwrap().starts_with("line 05000"));
}

/// Nothing is opened without a title and two different branches.
#[test]
fn an_incomplete_pull_request_is_not_opened() {
  let (connection, service) = serve();
  assert!(ask(&connection, json!({ "method": "open_pull", "title": " ", "source": "a", "target": "b" })).is_err());
  assert!(ask(&connection, json!({ "method": "open_pull", "title": "T", "source": "a", "target": "a" })).is_err());
  assert!(service.lock().unwrap().requests.is_empty());
}
