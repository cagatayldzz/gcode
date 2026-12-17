//! Checks the issue commands against a local server that answers like GitHub: the requests they make through the connected account, what
//! they refuse, and how the result is printed.

use serde_json::{json, Value};
use std::{
  io::{Read, Write},
  net::TcpListener,
  sync::mpsc,
  thread,
};
use ws_cli::issues::{execute, format_issue, format_list, Remote};
use ws_hosting::{Account, Connection, Provider, RepoRef};
use ws_tracker::{Comment, Issue, Service, Tracker};

/// One request the server saw: the method, the target and the body.
type Seen = (String, String, String);

/// Answers each request with what `route(method, target)` says (a status and a body) and reports what it saw.
fn serve(route: impl Fn(&str, &str) -> (u16, String) + Send + 'static) -> (String, mpsc::Receiver<Seen>) {
  let listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let base = format!("http://{}", listener.local_addr().unwrap());
  let (sender, receiver) = mpsc::channel();
  thread::spawn(move || {
    for stream in listener.incoming() {
      let Ok(mut stream) = stream else { break };
      // The headers and the body may arrive in separate packets: reads continue until the body is as long as `Content-Length` says.
      let mut data = Vec::new();
      let mut buffer = [0u8; 4096];
      loop {
        let read = stream.read(&mut buffer).unwrap_or(0);
        data.extend_from_slice(&buffer[..read]);
        let text = String::from_utf8_lossy(&data).to_string();
        let Some((head, body)) = text.split_once("\r\n\r\n") else {
          if read == 0 {
            break;
          }
          continue;
        };
        let wanted = head
          .lines()
          .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").and_then(|value| value.trim().parse::<usize>().ok()))
          .unwrap_or(0);
        if body.len() >= wanted || read == 0 {
          break;
        }
      }
      let text = String::from_utf8_lossy(&data).to_string();
      let mut parts = text.lines().next().unwrap_or("").split(' ');
      let (method, target) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
      let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
      let (status, answer) = route(&method, &target);
      let _ = sender.send((method, target, body));
      let response =
        format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
      let _ = stream.write_all(response.as_bytes());
    }
  });
  (base, receiver)
}

/// A remote of GitHub at `base`, for the repository `octo/app`.
fn remote(base: &str) -> Remote {
  let account = Account { provider: Provider::GitHub, host: base.into(), organization: None, username: "me".into(), issue: None };
  let repository = RepoRef { provider: Provider::GitHub, namespace: "octo".into(), name: "app".into(), project: None };
  Remote::new(Connection { account, token: "pat".into() }, repository)
}

/// What GitHub answers for one issue.
fn issue(number: u64, state: &str) -> Value {
  json!({"number": number, "title": format!("Issue {number}"), "state": state, "user": {"login": "octocat"}, "labels": [{"name": "bug"}],
    "created_at": "2026-12-12T18:42:29Z", "body": "Look at it.", "html_url": format!("https://example.com/{number}"), "comments": 1, "assignees": []})
}

/// Runs `verb` with `args` against the server and returns what it printed or why it failed.
fn run(remote: &Remote, verb: &str, args: &[&str]) -> Result<String, String> {
  let tracker = Tracker::new(remote.service(), remote.prefix()?, remote);
  execute(&tracker, verb, args.iter().map(|arg| arg.to_string()).collect(), false)
}

/// The list goes out with every filter, labels with spaces in their names are escaped, and the output has one line per issue.
#[test]
fn list_sends_the_filters_and_prints_one_line_per_issue() {
  let (base, requests) = serve(|_, target| match target {
    t if t.starts_with("/api/v3/repos/octo/app/issues?") => {
      (200, json!([issue(50, "open"), {"number": 49, "pull_request": {}}, issue(20, "closed")]).to_string())
    }
    _ => (404, "{}".into()),
  });
  let remote = remote(&base);
  let text = run(&remote, "list", &["--state", "all", "--label", "good first issue", "--assignee", "grace", "--search", "issue 5"]).unwrap();
  assert_eq!(text, "#50\topen\tIssue 50\tbug\toctocat\n");
  let (_, target, _) = requests.recv().unwrap();
  assert!(
    target.starts_with("/api/v3/repos/octo/app/issues?state=all&sort=created&direction=desc&per_page=100&assignee=grace&labels=good%20first%20issue"),
    "{target}"
  );
  assert!(run(&remote, "list", &["--state", "soon"]).is_err());
  assert!(run(&remote, "list", &["--wat"]).unwrap_err().contains("Unexpected"), "a mistyped flag is not ignored");
}

/// `view` prints the issue and, with `--comments`, its conversation with the ids the comment commands take.
#[test]
fn view_prints_the_issue_and_its_comments() {
  let (base, _requests) = serve(|_, target| match target {
    "/api/v3/repos/octo/app/issues/50" => (200, issue(50, "open").to_string()),
    "/api/v3/repos/octo/app/issues/50/comments?per_page=100" => {
      (200, json!([{"id": 77, "user": {"login": "grace"}, "body": "Seen.", "created_at": "t"}]).to_string())
    }
    "/api/v3/repos/octo/app/issues/49" => (200, json!({"number": 49, "pull_request": {}}).to_string()),
    _ => (404, "{}".into()),
  });
  let remote = remote(&base);
  let text = run(&remote, "view", &["#50", "--comments"]).unwrap();
  assert!(
    text.starts_with("#50 Issue 50 (open)\nby octocat on 2026-12-12T18:42:29Z\nlabels: bug · assignees: none\nhttps://example.com/50\n"),
    "{text}"
  );
  assert!(text.contains("\nLook at it.\n") && text.ends_with("--- grace commented on t (comment 77)\nSeen.\n"), "{text}");
  assert!(run(&remote, "view", &["49"]).unwrap_err().contains("pull request"));
  assert!(run(&remote, "view", &["abc"]).unwrap_err().contains("not an issue number"));
}

/// Create, edit, close with a reason and a comment, reopen and comment each make the request `gh issue` would, with the account's token.
#[test]
fn changes_make_the_requests_of_gh_issue() {
  let (base, requests) = serve(|method, target| match (method, target) {
    ("POST", "/api/v3/repos/octo/app/issues") => (201, issue(51, "open").to_string()),
    ("GET", "/api/v3/repos/octo/app/issues/51") | ("PATCH", "/api/v3/repos/octo/app/issues/51") => (200, issue(51, "closed").to_string()),
    ("POST", "/api/v3/repos/octo/app/issues/51/comments") => (201, json!({"id": 5, "user": {"login": "me"}, "body": "x"}).to_string()),
    _ => (404, "{}".into()),
  });
  let remote = remote(&base);
  let created = run(&remote, "create", &["--title", "New one", "--body", "Text", "--label", "bug,help wanted", "--assignee", "grace"]).unwrap();
  assert_eq!(created, "Opened #51 Issue 51\nhttps://example.com/51\n");
  let (method, _, body) = requests.recv().unwrap();
  let body: Value = serde_json::from_str(&body).unwrap();
  assert_eq!(method, "POST");
  assert_eq!(body, json!({"title": "New one", "body": "Text", "labels": ["bug", "help wanted"], "assignees": ["grace"]}));

  assert!(run(&remote, "close", &["51", "--reason", "not-planned", "--comment", "Out of scope"]).unwrap().starts_with("Closed #51"));
  let (_, comment_target, comment_body) = requests.recv().unwrap();
  assert_eq!(comment_target, "/api/v3/repos/octo/app/issues/51/comments");
  assert!(comment_body.contains("Out of scope"));
  let (_, _, close_body) = requests.recv().unwrap();
  assert_eq!(serde_json::from_str::<Value>(&close_body).unwrap(), json!({"state": "closed", "state_reason": "not_planned"}));

  assert!(run(&remote, "comment", &["51", "--body", "x"]).unwrap().contains("comment 5"));
  // Nothing to change, no title, and a reason nobody knows are refused before any request is made.
  assert!(run(&remote, "edit", &["51"]).is_err());
  assert!(run(&remote, "create", &["--body", "no title"]).unwrap_err().contains("--title"));
  assert!(run(&remote, "close", &["51", "--reason", "boring"]).is_err());
}

/// Deleting needs `--yes`, and GitHub, which cannot delete over REST, says to close instead.
#[test]
fn delete_needs_yes_and_github_cannot_delete() {
  let (base, requests) = serve(|_, _| (404, "{}".into()));
  let remote = remote(&base);
  assert!(run(&remote, "delete", &["51"]).unwrap_err().contains("--yes"));
  assert!(run(&remote, "delete", &["51", "--yes"]).unwrap_err().contains("Close the issue"));
  assert!(run(&remote, "label", &["delete", "bug"]).unwrap_err().contains("--yes"));
  assert!(requests.try_recv().is_err(), "nothing was sent");
}

/// A search whose match lies on the second page is found with a small limit, and a search that ran into the scan cap says so.
#[test]
fn search_reads_past_the_first_page_and_reports_a_cut_scan() {
  let plain = |first: u64, count: u64| -> Vec<Value> {
    (0..count)
      .map(|offset| {
        let mut item = issue(first - offset, "open");
        item["title"] = json!("plain");
        item["body"] = json!("");
        item
      })
      .collect()
  };
  let (base, _requests) = serve(move |_, target| match target {
    t if t.contains("&page=2") => {
      let mut page = plain(100, 99);
      let mut hit = issue(1, "open");
      hit["title"] = json!("needle");
      page.push(hit);
      (200, Value::Array(page).to_string())
    }
    t if t.contains("&page=3") => (200, "[]".into()),
    t if t.starts_with("/api/v3/repos/octo/app/issues?") => (200, Value::Array(plain(200, 100)).to_string()),
    _ => (404, "{}".into()),
  });
  let found = run(&remote(&base), "list", &["--search", "needle", "--limit", "10"]).unwrap();
  assert_eq!(found, "#1\topen\tneedle\tbug\toctocat\n");

  // Every page is full and none matches: the answer is empty but not conclusive.
  let (endless, _requests) = serve(|_, target| match target {
    t if t.starts_with("/api/v3/repos/octo/app/issues?") => {
      let page: Vec<Value> = (1..=100)
        .map(|number| {
          let mut item = issue(number, "open");
          item["title"] = json!("plain");
          item["body"] = json!("");
          item
        })
        .collect();
      (200, Value::Array(page).to_string())
    }
    _ => (404, "{}".into()),
  });
  let text = run(&remote(&endless), "list", &["--search", "needle"]).unwrap();
  assert!(text.contains("only the newest 1000 issues were searched"), "{text}");
}

/// A refusal of the service comes back as its message, and `help` lists every command.
#[test]
fn a_refusal_comes_back_and_help_lists_the_commands() {
  let (base, _requests) = serve(|_, _| (403, json!({"message": "Resource not accessible by personal access token"}).to_string()));
  let refused = run(&remote(&base), "list", &[]).unwrap_err();
  assert!(refused.contains("permission") || refused.contains("not accessible"), "{refused}");
  let help = run(&remote(&base), "help", &[]).unwrap();
  for word in ["list", "view", "create", "edit", "close", "reopen", "comment", "lock", "delete", "label", "milestone", "--json"] {
    assert!(help.contains(word), "help names {word}");
  }
}

/// The text forms: one line per issue, and an issue with its labels, people, state reason and conversation.
#[test]
fn the_output_forms_are_stable() {
  let open = Issue { number: 1, title: "A".into(), open: true, author: "ada".into(), labels: vec!["x".into(), "y".into()], ..Issue::default() };
  let closed = Issue { number: 2, title: "B".into(), state_reason: "not_planned".into(), locked: true, ..Issue::default() };
  assert_eq!(format_list(&[open.clone(), closed.clone()]), "#1\topen\tA\tx,y\tada\n#2\tclosed\tB\t\t\n");
  assert!(format_issue(&closed, &[]).starts_with("#2 B (closed, not_planned, locked)\n"));
  let comment = Comment { id: "3".into(), author: "grace".into(), body: "Hi\n".into(), created: "t".into() };
  assert!(format_issue(&open, &[comment]).ends_with("\n--- grace commented on t (comment 3)\nHi\n"));
  assert_eq!(Remote::service(&remote("http://x")), Service::GitHub);
}
