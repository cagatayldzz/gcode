//! Reads the check runs of a pull request page by page from a local double of GitHub, and says when some could not be read.

use serde_json::{json, Value};
use std::{
  io::{Read as _, Write as _},
  net::TcpListener,
  sync::{Arc, Mutex},
  thread,
};
use ws_hosting::{failed_checks, review_status, Account, Connection, Provider, RepoRef, ReviewStatus};

/// The commit the pull request of the double ends at.
const HEAD: &str = "abc123";

/// What the double answers for one page of check runs.
#[derive(Clone)]
enum Page {
  /// The runs of the page, with the page its `Link` header names next.
  Runs(Vec<Value>, Option<usize>),
  /// The service fails with this status.
  Fails(u16),
  /// The connection closes before an answer.
  Drops,
}

/// Starts a double that announces `total` check runs and serves `pages`, and reports the path of every request.
fn serve(total: usize, pages: Vec<Page>) -> (Connection, Arc<Mutex<Vec<String>>>) {
  let listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let base = format!("http://{}", listener.local_addr().unwrap());
  let requests = Arc::new(Mutex::new(Vec::new()));
  let (seen, host) = (requests.clone(), base.clone());
  thread::spawn(move || {
    for stream in listener.incoming() {
      let Ok(mut stream) = stream else { break };
      let (mut data, mut buffer) = (Vec::new(), [0u8; 4096]);
      // Only reads are made here, so the request ends with its headers.
      while !data.windows(4).any(|end| end == b"\r\n\r\n") {
        let read = stream.read(&mut buffer).unwrap_or(0);
        if read == 0 {
          break;
        }
        data.extend_from_slice(&buffer[..read]);
      }
      let text = String::from_utf8_lossy(&data);
      let target = text.split(' ').nth(1).unwrap_or_default().to_owned();
      seen.lock().unwrap().push(target.clone());
      let (path, query) = target.split_once('?').unwrap_or((&target, ""));
      let mut link = String::new();
      let (status, body) = match path.trim_start_matches("/api/v3/repos/octo/app/") {
        "pulls/7" => (200, json!({ "head": { "sha": HEAD } })),
        "pulls/7/reviews" => (200, json!([])),
        path if path == format!("commits/{HEAD}/status") => (200, json!({ "total_count": 0, "statuses": [] })),
        path if path == format!("commits/{HEAD}/check-runs") => {
          let at = query.split('&').find_map(|part| part.strip_prefix("page=")).map_or(1, |page| page.parse().unwrap());
          match pages[at - 1].clone() {
            Page::Runs(runs, next) => {
              if let Some(next) = next {
                link = format!("Link: <{host}/api/v3/repos/octo/app/{path}?per_page=100&page={next}>; rel=\"next\"\r\n");
              }
              (200, json!({ "total_count": total, "check_runs": runs }))
            }
            Page::Fails(status) => (status, json!({ "message": "Server Error" })),
            Page::Drops => continue,
          }
        }
        _ => (404, json!({})),
      };
      let body = body.to_string();
      let _ = write!(
        stream,
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n{link}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
      );
    }
  });
  let account = Account { provider: Provider::GitHub, host: base, organization: None, username: "me".into(), issue: None };
  (Connection { account, token: "pat".into() }, requests)
}

/// The completed runs `from..to`, named by their number, all ending the same way.
fn runs(from: usize, to: usize, conclusion: &str) -> Vec<Value> {
  (from..to).map(|at| json!({ "name": format!("check {at}"), "status": "completed", "conclusion": conclusion })).collect()
}

/// Reads the pull request of the double, as the views and the merge preflight do.
fn read(connection: &Connection) -> ReviewStatus {
  let repository = RepoRef { provider: Provider::GitHub, namespace: "octo".into(), name: "app".into(), project: None };
  review_status(connection, &repository, 7).unwrap()
}

/// How many pages of check runs were asked for.
fn pages_asked(requests: &Mutex<Vec<String>>) -> usize {
  requests.lock().unwrap().iter().filter(|target| target.contains("/check-runs")).count()
}

/// A commit without checks is a complete, empty answer.
#[test]
fn no_check_runs_are_a_complete_answer() {
  let (connection, requests) = serve(0, vec![Page::Runs(Vec::new(), None)]);
  let status = read(&connection);
  assert!(status.checks.is_empty() && !status.checks_incomplete);
  assert_eq!(pages_asked(&requests), 1);
}

/// A full page without a continuation is all there is.
#[test]
fn exactly_one_full_page_is_complete() {
  let (connection, requests) = serve(100, vec![Page::Runs(runs(0, 100, "success"), None)]);
  let status = read(&connection);
  assert_eq!((status.checks.len(), status.checks_incomplete), (100, false));
  assert_eq!(pages_asked(&requests), 1);
}

/// The failure that only the second page holds reaches what the merge preflight looks at, for the same commit.
#[test]
fn a_failure_on_the_second_page_is_read() {
  let (connection, requests) = serve(101, vec![Page::Runs(runs(0, 100, "success"), Some(2)), Page::Runs(runs(100, 101, "failure"), None)]);
  let status = read(&connection);
  assert_eq!((status.checks.len(), status.checks_incomplete), (101, false));
  assert_eq!(failed_checks(&status.checks), ["check 100"]);
  assert_eq!(pages_asked(&requests), 2);
  assert!(requests.lock().unwrap().iter().filter(|target| target.contains("/check-runs")).all(|target| target.contains(HEAD)));
}

/// A later page that fails leaves what was read, with its failures, and says that it is not all.
#[test]
fn a_later_page_that_cannot_be_read_marks_the_checks_incomplete() {
  for failure in [Page::Fails(500), Page::Drops] {
    let mut first = runs(0, 99, "success");
    first.extend(runs(99, 100, "failure"));
    let (connection, _) = serve(101, vec![Page::Runs(first, Some(2)), failure]);
    let status = read(&connection);
    assert_eq!((status.checks.len(), status.checks_incomplete), (100, true));
    assert_eq!(failed_checks(&status.checks), ["check 99"]);
  }
}

/// A listing that stops short of its own count is not a complete one.
#[test]
fn a_listing_that_ends_early_is_incomplete() {
  let (connection, _) = serve(101, vec![Page::Runs(runs(0, 100, "success"), None)]);
  let status = read(&connection);
  assert_eq!((status.checks.len(), status.checks_incomplete), (100, true));
}

/// A continuation that leads back ends the reading instead of going round.
#[test]
fn a_repeated_pagination_link_ends_the_listing_as_incomplete() {
  let (connection, requests) = serve(300, vec![Page::Runs(runs(0, 100, "success"), Some(2)), Page::Runs(runs(100, 200, "failure"), Some(2))]);
  let status = read(&connection);
  assert!(status.checks_incomplete);
  assert!(pages_asked(&requests) <= 2);
}

/// Without a first page there is nothing partial to show, so the failure is reported as before.
#[test]
fn a_first_page_that_cannot_be_read_is_an_error() {
  let (connection, _) = serve(1, vec![Page::Fails(500)]);
  let repository = RepoRef { provider: Provider::GitHub, namespace: "octo".into(), name: "app".into(), project: None };
  assert!(review_status(&connection, &repository, 7).is_err());
}
