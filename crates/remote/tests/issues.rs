//! What a phone is told about repositories and issues, and what it may change, against a local double of GitHub, GitLab and Azure
//! Boards. The answers are compared with `fixtures/issues.json`, which the mobile app's tests read too.

// A client of the server, shared with the server tests.
#[path = "support/client.rs"]
mod client;

use client::Client;
use serde_json::{json, Value};
use std::{
  io::{Read as _, Write as _},
  net::TcpListener,
  path::Path,
  process::Command,
  sync::{Arc, Mutex},
  thread,
};
use ws_hosting::{Account, Accounts, Connection, MemoryStore, Provider, RepoRef, TokenStore};
use ws_remote::{hosted, repositories, Identity, Method, Server};

/// What the double holds.
#[derive(Default)]
struct Service {
  /// The token may read but not change.
  read_only: bool,
  closed: bool,
  title: String,
  /// The changes that reached the service, as method, path and body; the empty ones that only ask what is allowed are not kept.
  changes: Vec<(String, String, Value)>,
}

/// One GitHub or GitLab issue.
fn issue(service: &Service, number: u64) -> Value {
  let state = if service.closed { "closed" } else { "open" };
  json!({ "number": number, "iid": number, "title": service.title, "body": "Steps", "description": "Steps", "state": state,
    "user": { "login": "ann" }, "author": { "username": "ann" }, "html_url": "https://example.test/issues/7",
    "web_url": "https://example.test/issues/7", "labels": [{ "name": "bug" }], "assignees": [], "comments": 1,
    "updated_at": "2026-01-02T00:00:00Z" })
}

/// One Azure work item.
fn work_item(service: &Service) -> Value {
  let state = if service.closed { "Closed" } else { "Active" };
  json!({ "id": 7, "fields": { "System.Title": service.title, "System.State": state, "System.Description": "<div>Steps</div>" } })
}

/// The answer of the double to one request.
fn route(service: &mut Service, method: &str, target: &str, body: &Value) -> (u16, Value) {
  let path = target.split('?').next().unwrap_or(target);
  // A request with nothing in it asks what the token may do.
  let probe = method == "POST" && (body == &json!({}) || body == &json!([]));
  if method != "GET" && !probe && !path.ends_with("/wiql") {
    service.changes.push((method.into(), path.into(), body.clone()));
  }
  if method != "GET" && service.read_only && !path.ends_with("/wiql") {
    return (403, json!({ "message": "Resource not accessible" }));
  }
  if probe {
    return (422, json!({}));
  }
  let comment =
    json!({ "id": 3, "user": { "login": "bob" }, "author": { "username": "bob" }, "body": "Seen it", "created_at": "2026-01-03T00:00:00Z" });
  if path.contains("/_apis/wit/") {
    let answer = match (method, path.rsplit('/').next().unwrap_or_default()) {
      ("GET" | "PATCH", "7") => {
        if body[0]["path"] == "/fields/System.State" {
          service.closed = body[0]["value"] == "Closed";
        }
        work_item(service)
      }
      ("POST", "comments") => json!({ "id": 3, "text": body["text"] }),
      ("POST", "$Task") => work_item(service),
      _ => return (404, json!({})),
    };
    return (200, answer);
  }
  let Some((_, rest)) = path.split_once("/issues") else { return (404, json!({})) };
  // GitLab words an open issue differently.
  let gitlab = path.starts_with("/api/v4/");
  let issue = |service: &Service, number| {
    let mut told = issue(service, number);
    if gitlab && !service.closed {
      told["state"] = "opened".into();
    }
    told
  };
  let answer = match (method, rest) {
    ("GET", "") if target.contains("page=2") => json!([]),
    ("GET", "") => json!([issue(service, 7)]),
    ("GET", "/7") => issue(service, 7),
    ("GET", "/7/comments" | "/7/notes") => json!([comment]),
    ("POST", "") => issue(service, 8),
    ("POST", "/7/comments" | "/7/notes") => comment,
    ("PATCH" | "PUT", "/7") => {
      if body["state"] == "closed" || body["state_event"] == "close" {
        service.closed = true;
      }
      issue(service, 7)
    }
    _ => return (404, json!({})),
  };
  (200, answer)
}

/// Starts the double and connects to it as to one of the services.
fn serve(provider: Provider) -> (Connection, RepoRef, Arc<Mutex<Service>>) {
  let service = Arc::new(Mutex::new(Service { title: "Bug".into(), ..Service::default() }));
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
      let body = text.split_once("\r\n\r\n").and_then(|(_, body)| serde_json::from_str(body).ok()).unwrap_or(Value::Null);
      let (status, body) = route(&mut shared.lock().unwrap(), method, target, &body);
      let body = body.to_string();
      let _ =
        write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    }
  });
  let organization = (provider == Provider::AzureDevOps).then(|| "org".to_string());
  let account = Account { provider, host: base, organization, username: "me".into(), issue: None };
  let project = (provider == Provider::AzureDevOps).then(|| "shop".to_string());
  let namespace = if provider == Provider::AzureDevOps { "org" } else { "octo" };
  let repository = RepoRef { provider, namespace: namespace.into(), name: "app".into(), project };
  (Connection { account, token: "secret-token".into() }, repository, service)
}

/// Answers a request line as the computer does.
fn ask(connection: &Connection, repository: &RepoRef, mut request: Value) -> Result<Value, String> {
  request["project"] = json!("/sample");
  let method: Method = serde_json::from_value(request).unwrap();
  hosted(&method, Path::new("/sample"), connection, repository)
}

/// The answers both sides hold themselves against.
fn fixtures() -> Value {
  serde_json::from_str(include_str!("fixtures/issues.json")).unwrap()
}

/// The changes that reached the service, without their bodies.
fn changes(service: &Mutex<Service>) -> Vec<String> {
  service.lock().unwrap().changes.iter().map(|(method, path, _)| format!("{method} {path}")).collect()
}

/// The list and one issue are sent as the mobile app is tested to read them.
#[test]
fn tells_the_issues_of_a_repository() {
  let (connection, repository, _) = serve(Provider::GitHub);
  let list = ask(&connection, &repository, json!({ "method": "issues", "state": "open", "pages": 1 })).unwrap();
  assert_eq!(list, fixtures()["issues"]);
  let detail = ask(&connection, &repository, json!({ "method": "issue", "number": 7 })).unwrap();
  assert_eq!(detail, fixtures()["issue"]);
}

/// Only repositories an account serves are listed, and neither a token nor a login is named.
#[test]
fn lists_repositories_and_services_without_secrets() {
  let folder = tempfile::tempdir().unwrap();
  let git = |arguments: &[&str]| assert!(Command::new("git").arg("-C").arg(folder.path()).args(arguments).status().unwrap().success());
  git(&["init", "--quiet"]);
  git(&["remote", "add", "origin", "https://github.com/octo/app.git"]);
  let account = Account { provider: Provider::GitHub, host: "github.com".into(), organization: None, username: "me".into(), issue: None };
  let accounts = Accounts { items: vec![account.clone()], namespace: None };
  let path = folder.path().to_string_lossy().into_owned();
  let projects = vec![(path.clone(), "App".to_string(), accounts)];
  let sent = repositories(&projects, |accounts| {
    let store = MemoryStore::default();
    store.set(&accounts.items[0].key(), "secret-token").unwrap();
    Box::new(store)
  });
  let mut expected = fixtures()["repositories"].clone();
  expected["repositories"][0]["project"] = path.into();
  assert_eq!(sent, expected);
  // Without a token the account serves nothing.
  let sent = repositories(&projects, |_| Box::new(MemoryStore::default()));
  assert_eq!(sent, json!({ "repositories": [], "providers": [] }));
}

/// Creating, commenting and closing reach each of the three services.
#[test]
fn creates_comments_and_closes_on_every_service() {
  for provider in [Provider::GitHub, Provider::GitLab, Provider::AzureDevOps] {
    let (connection, repository, service) = serve(provider);
    ask(&connection, &repository, json!({ "method": "create_issue", "title": " Bug ", "body": "Steps" })).unwrap();
    ask(&connection, &repository, json!({ "method": "comment_issue", "number": 7, "text": "Seen it" })).unwrap();
    ask(&connection, &repository, json!({ "method": "set_issue_state", "number": 7, "open": false, "reason": "completed" })).unwrap();
    assert!(service.lock().unwrap().closed, "{provider:?}");
    assert_eq!(changes(&service).len(), 3, "{provider:?}: {:?}", changes(&service));
    // Asked again for what already holds, nothing is sent.
    ask(&connection, &repository, json!({ "method": "set_issue_state", "number": 7, "open": false })).unwrap();
    assert_eq!(changes(&service).len(), 3);
  }
}

/// An edit names the words that were seen; words changed meanwhile are not replaced.
#[test]
fn does_not_replace_words_that_changed() {
  let (connection, repository, service) = serve(Provider::GitHub);
  let seen = ask(&connection, &repository, json!({ "method": "issue", "number": 7 })).unwrap()["revision"].clone();
  service.lock().unwrap().title = "Changed elsewhere".into();
  let edit = json!({ "method": "edit_issue", "number": 7, "seen": seen, "title": "Mine" });
  assert!(ask(&connection, &repository, edit).unwrap_err().contains("changed since"));
  assert!(changes(&service).is_empty());
  let seen = ask(&connection, &repository, json!({ "method": "issue", "number": 7 })).unwrap()["revision"].clone();
  let edit = json!({ "method": "edit_issue", "number": 7, "seen": seen, "labels": ["ui"] });
  ask(&connection, &repository, edit).unwrap();
  // Only what was named is written.
  let sent = service.lock().unwrap().changes[0].2.clone();
  assert_eq!(sent, json!({ "labels": ["ui"], "assignees": [] }));
}

/// A token that may only read lists and shows, and every change is refused before it is sent.
#[test]
fn refuses_changes_with_read_only_access() {
  let (connection, repository, service) = serve(Provider::GitHub);
  service.lock().unwrap().read_only = true;
  let list = ask(&connection, &repository, json!({ "method": "issues", "state": "open", "pages": 1 })).unwrap();
  assert_eq!(list["write"], false);
  for request in [
    json!({ "method": "create_issue", "title": "Bug" }),
    json!({ "method": "edit_issue", "number": 7, "seen": "x", "title": "Mine" }),
    json!({ "method": "comment_issue", "number": 7, "text": "Seen it" }),
    json!({ "method": "set_issue_state", "number": 7, "open": false }),
  ] {
    assert!(ask(&connection, &repository, request).unwrap_err().contains("may not change"));
  }
  assert!(changes(&service).is_empty());
}

/// A comment whose answer was lost is sent again under its operation id and posted once.
#[test]
fn posts_a_comment_once_when_its_answer_is_lost() {
  let (connection, repository, service) = serve(Provider::GitHub);
  let identity = Identity::generate(0).unwrap();
  let server = Server::start(&identity, "Test".into(), move |call| {
    let _ = call.reply.send(hosted(&call.method, Path::new("/sample"), &connection, &repository));
  })
  .unwrap();
  let greet = || {
    let mut client = Client::connect(server.port());
    client.ask(json!({ "id": 1, "method": "hello", "token": identity.token }));
    client
  };
  let request = json!({ "id": 2, "method": "comment_issue", "project": "/sample", "number": 7, "text": "Seen it", "operation": "c1" });
  // The first connection ends before its answer is read.
  let mut first = greet();
  first.send(request.clone());
  for _ in 0..500 {
    if !changes(&service).is_empty() {
      break;
    }
    thread::sleep(std::time::Duration::from_millis(10));
  }
  drop(first);
  let answer = greet().ask(request);
  assert_eq!(answer["ok"], json!({ "number": 7 }));
  assert_eq!(changes(&service), ["POST /api/v3/repos/octo/app/issues/7/comments"]);
}
