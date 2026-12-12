//! Checks the issues commands: what is read from the services' answers, the requests they make and how the result is printed.

use serde_json::json;
use std::{
  io::{Read, Write},
  net::TcpListener,
  sync::mpsc,
  thread,
};
use ws_cli::issues::{format_issue, format_list, list, list_path, parse_issue, parse_issues, show};
use ws_hosting::{Account, Connection, Provider, RepoRef};

/// Answers each request with what `route` says (a status and a body) and reports the request lines it saw.
fn serve(route: impl Fn(&str) -> (u16, String) + Send + 'static) -> (String, mpsc::Receiver<String>) {
  let listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let base = format!("http://{}", listener.local_addr().unwrap());
  let (sender, receiver) = mpsc::channel();
  thread::spawn(move || {
    for stream in listener.incoming() {
      let Ok(mut stream) = stream else { break };
      let mut buffer = [0u8; 8192];
      let read = stream.read(&mut buffer).unwrap_or(0);
      let text = String::from_utf8_lossy(&buffer[..read]).to_string();
      let target = text.lines().next().unwrap_or("").split(' ').nth(1).unwrap_or("").to_string();
      let (status, answer) = route(&target);
      let _ = sender.send(target);
      let response =
        format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
      let _ = stream.write_all(response.as_bytes());
    }
  });
  (base, receiver)
}

/// A connection of `provider` to the service at `base`.
fn connection(provider: Provider, base: &str) -> Connection {
  Connection { account: Account { provider, host: base.into(), organization: None, username: "me".into(), issue: None }, token: "pat".into() }
}

/// The repository `octo/app` on GitHub.
fn github_repo() -> RepoRef {
  RepoRef { provider: Provider::GitHub, namespace: "octo".into(), name: "app".into(), project: None }
}

/// What GitHub answers for two issues and a pull request.
fn github_answer() -> String {
  json!([
    { "number": 50, "title": "[P3] Evaluate shared Rust game core", "state": "open", "user": { "login": "octocat" },
      "labels": [{ "name": "enhancement" }], "created_at": "2026-12-12T18:42:29Z", "body": "Look at it." },
    { "number": 49, "title": "A pull request", "state": "open", "user": { "login": "octocat" }, "labels": [], "created_at": "x", "pull_request": {} },
    { "number": 20, "title": "[P1] Enable Android release lint", "state": "closed", "user": { "login": "octocat" },
      "labels": [{ "name": "bug" }, { "name": "android" }], "created_at": "2026-12-11T10:00:00Z", "body": null },
  ])
  .to_string()
}

/// A GitHub answer gives issues without the pull requests, with their labels and authors.
#[test]
fn github_issues_are_read_without_pull_requests() {
  let issues = parse_issues(Provider::GitHub, &serde_json::from_str(&github_answer()).unwrap());
  assert_eq!(issues.iter().map(|issue| issue.number).collect::<Vec<_>>(), [50, 20]);
  assert_eq!(issues[0].labels, ["enhancement"]);
  assert_eq!(issues[0].author, "octocat");
  assert!(issues[0].open && !issues[1].open);
  assert_eq!(issues[1].labels, ["bug", "android"]);
  assert_eq!(issues[1].body, "", "a missing text is empty");
}

/// A GitLab answer uses `iid`, `opened`, `description` and plain label names.
#[test]
fn gitlab_issues_are_read() {
  let issue = parse_issue(
    Provider::GitLab,
    &json!({ "iid": 7, "title": "Bug", "state": "opened", "author": { "username": "ada" }, "labels": ["a", "b"], "created_at": "t", "description": "Text" }),
  )
  .unwrap();
  assert_eq!((issue.number, issue.open, issue.author.as_str(), issue.body.as_str()), (7, true, "ada", "Text"));
  assert_eq!(issue.labels, ["a", "b"]);
  // Azure DevOps work items are not read here.
  assert!(parse_issue(Provider::AzureDevOps, &json!({ "number": 1 })).is_none());
}

/// The list request asks the repository's own issues in the state wanted, and GitLab's word for open is `opened`.
#[test]
fn the_list_request_names_the_repository_and_the_state() {
  let github = list_path(Provider::GitHub, &github_repo(), "closed").unwrap();
  assert!(github.starts_with("/repos/octo/app/issues?state=closed&"), "{github}");
  let gitlab_repo = RepoRef { provider: Provider::GitLab, namespace: "group/sub".into(), name: "app".into(), project: None };
  let gitlab = list_path(Provider::GitLab, &gitlab_repo, "open").unwrap();
  assert!(gitlab.contains("/issues?state=opened&"), "{gitlab}");
  let azure = RepoRef { provider: Provider::AzureDevOps, namespace: "org".into(), name: "r".into(), project: Some("P".into()) };
  assert!(list_path(Provider::AzureDevOps, &azure, "open").is_err());
}

/// The list and one issue are read from the service with the account's token, and a refusal comes back as the service's message.
#[test]
fn issues_are_listed_and_shown_through_the_account() {
  let (base, requests) = serve(|target| match target {
    t if t.starts_with("/api/v3/repos/octo/app/issues?state=open") => (200, github_answer()),
    "/api/v3/repos/octo/app/issues/50" => (
      200,
      json!({ "number": 50, "title": "Core", "state": "open", "user": { "login": "octocat" }, "labels": [], "created_at": "t", "body": "Text" })
        .to_string(),
    ),
    "/api/v3/repos/octo/app/issues/49" => (200, json!({ "number": 49, "title": "PR", "pull_request": {}, "labels": [] }).to_string()),
    _ => (403, json!({ "message": "Resource not accessible by personal access token" }).to_string()),
  });
  let github = connection(Provider::GitHub, &base);
  let issues = list(&github, &github_repo(), "open").unwrap();
  assert_eq!(issues.len(), 2);
  assert!(requests.recv().unwrap().starts_with("/api/v3/repos/octo/app/issues?state=open"));
  assert_eq!(show(&github, &github_repo(), 50).unwrap().body, "Text");
  assert!(show(&github, &github_repo(), 49).unwrap_err().contains("pull request"));
  let refused = list(&github, &github_repo(), "closed").unwrap_err();
  assert!(refused.contains("permission") || refused.contains("not accessible"), "{refused}");
}

/// The printed list has one tab-separated line per issue, and an issue prints its text under its heading.
#[test]
fn the_output_has_one_line_per_issue_and_the_text_of_one() {
  let issues = parse_issues(Provider::GitHub, &serde_json::from_str(&github_answer()).unwrap());
  assert_eq!(
    format_list(&issues),
    "#50\topen\t[P3] Evaluate shared Rust game core\tenhancement\toctocat\n#20\tclosed\t[P1] Enable Android release lint\tbug,android\toctocat\n"
  );
  let text = format_issue(&issues[0]);
  assert!(text.starts_with("#50 [P3] Evaluate shared Rust game core (open)\nby octocat on 2026-12-12T18:42:29Z · labels: enhancement\n"));
  assert!(text.ends_with("\nLook at it.\n"));
  assert_eq!(issues[0].to_json()["state"], "open");
}
