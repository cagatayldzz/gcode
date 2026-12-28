//! A phone's search streams over the connection and stops when that is closed; its replacement writes only previewed files that
//! have not changed.

// A client of the server, shared with the other tests of the server.
#[path = "support/client.rs"]
mod client;

use client::Client;
use serde_json::{json, Value};
use std::{fs, path::Path};
use ws_remote::{replace, replace_preview, Identity, Method, Reviewed, SearchQuery, Server, MATCH_LIMIT};

/// A query for this text.
fn query(text: &str) -> SearchQuery {
  SearchQuery { query: text.into(), ..Default::default() }
}

/// Fills a folder with files that each hold one match.
fn tree(root: &Path, files: usize) {
  for number in 0..files {
    let folder = root.join(format!("src/{}", number % 20));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(format!("{number}.txt")), "a needle here\n").unwrap();
  }
}

/// A server that answers a search with this folder, and a paired client of it.
fn connect(root: &Path) -> (Server, Identity) {
  let identity = Identity::generate(0).unwrap();
  let root = root.to_path_buf();
  let server = Server::start(&identity, "Test".into(), move |call| {
    let answer = match call.method {
      Method::Search { .. } => Ok(json!({ "root": root })),
      _ => Err("No.".to_string()),
    };
    let _ = call.reply.send(answer);
  })
  .unwrap();
  (server, identity)
}

/// A client that has greeted the server.
fn greeted(server: &Server, identity: &Identity) -> Client {
  let mut client = Client::connect(server.port());
  client.ask(json!({ "id": 1, "method": "hello", "token": identity.token }));
  client
}

/// Reads a search to its end: the matches and the line that ended it.
fn read_all(client: &mut Client, first: Value) -> (Vec<Value>, Value) {
  let (mut matches, mut line) = (Vec::new(), first);
  loop {
    match line["matches"].as_array() {
      Some(found) => matches.extend(found.clone()),
      None if line["ping"] == true => {}
      None => return (matches, line),
    }
    line = client.read();
  }
}

/// The matches of a large tree arrive in several lines, up to the limit.
#[test]
fn streams_a_large_tree() {
  let root = tempfile::tempdir().unwrap();
  tree(root.path(), MATCH_LIMIT + 500);
  let (server, identity) = connect(root.path());
  let mut client = greeted(&server, &identity);
  let first = client.ask(json!({ "id": 2, "method": "search", "project": "p", "query": "needle" }));
  assert!(first["matches"].as_array().unwrap().len() < MATCH_LIMIT);
  let (matches, end) = read_all(&mut client, first);
  assert_eq!(matches.len(), MATCH_LIMIT);
  assert_eq!(end["done"]["truncated"], true);
  assert_eq!(
    (matches[0]["before"].as_str(), matches[0]["match"].as_str(), matches[0]["after"].as_str()),
    (Some("a "), Some("needle"), Some(" here"))
  );
}

/// Case, word, regex and path filters narrow what is found, and a broken expression is said.
#[test]
fn filters_the_search() {
  let root = tempfile::tempdir().unwrap();
  fs::create_dir(root.path().join("docs")).unwrap();
  fs::write(root.path().join("a.rs"), "Needle needles needle\n").unwrap();
  fs::write(root.path().join("docs/b.md"), "needle\n").unwrap();
  let (server, identity) = connect(root.path());
  for (filters, expected) in [
    (json!({}), 4),
    (json!({ "case_sensitive": true }), 3),
    (json!({ "whole_word": true }), 3),
    (json!({ "regex": true, "query": "need(le)s" }), 1),
    (json!({ "include": "*.md" }), 1),
    (json!({ "exclude": "docs" }), 3),
  ] {
    let mut request = json!({ "id": 2, "method": "search", "project": "p", "query": "needle" });
    request.as_object_mut().unwrap().extend(filters.as_object().unwrap().clone());
    let mut client = greeted(&server, &identity);
    let first = client.ask(request);
    let (matches, _) = read_all(&mut client, first);
    assert_eq!(matches.len(), expected, "{filters}");
  }
  let mut client = greeted(&server, &identity);
  assert!(client.ask(json!({ "id": 2, "method": "search", "project": "p", "query": "(", "regex": true }))["error"].is_string());
}

/// Closing the connection in the middle of a search changes nothing and leaves the server serving.
#[test]
fn closing_cancels_without_edits() {
  let root = tempfile::tempdir().unwrap();
  tree(root.path(), 3_000);
  let (server, identity) = connect(root.path());
  let mut client = greeted(&server, &identity);
  client.ask(json!({ "id": 2, "method": "search", "project": "p", "query": "needle" }));
  drop(client);
  let mut next = greeted(&server, &identity);
  let first = next.ask(json!({ "id": 2, "method": "search", "project": "p", "query": "needle", "include": "src/0" }));
  assert_eq!(read_all(&mut next, first).0.len(), 150);
  assert_eq!(fs::read_to_string(root.path().join("src/0/0.txt")).unwrap(), "a needle here\n");
}

/// A preview changes nothing; applying it leaves alone a file that changed since, one with unsaved text and one not named.
#[test]
fn replaces_only_what_was_reviewed() {
  let root = tempfile::tempdir().unwrap();
  let read = |name: &str| fs::read_to_string(root.path().join(name)).unwrap();
  for name in ["kept.txt", "changed.txt", "open.txt", "left.txt"] {
    fs::write(root.path().join(name), "old\r\nold\n").unwrap();
  }
  let preview = replace_preview(root.path(), &query("old"), "new", false).unwrap();
  assert_eq!(preview["files"].as_array().unwrap().len(), 4);
  assert_eq!(preview["files"][0]["lines"][0], json!({ "line": 1, "before": "old", "after": "new" }));
  assert_eq!(read("kept.txt"), "old\r\nold\n");
  let reviewed: Vec<Reviewed> = preview["files"]
    .as_array()
    .unwrap()
    .iter()
    .filter(|file| file["path"] != "left.txt")
    .map(|file| Reviewed { path: file["path"].as_str().unwrap().into(), revision: file["revision"].as_str().unwrap().into() })
    .collect();
  fs::write(root.path().join("changed.txt"), "old, and more\n").unwrap();
  let answer = replace(root.path(), &query("old"), "new", false, &reviewed, &[root.path().join("open.txt")]).unwrap();
  assert_eq!(answer["written"], json!(["kept.txt"]));
  assert_eq!(answer["failed"], json!([{ "path": "changed.txt", "reason": "changed" }, { "path": "open.txt", "reason": "unsaved" }]));
  assert_eq!(read("kept.txt"), "new\r\nnew\n");
  assert_eq!(read("changed.txt"), "old, and more\n");
  assert_eq!(read("open.txt"), "old\r\nold\n");
  assert_eq!(read("left.txt"), "old\r\nold\n");
}

/// A named path outside the folder is not written.
#[test]
fn replaces_nothing_outside() {
  let outside = tempfile::tempdir().unwrap();
  fs::write(outside.path().join("secret.txt"), "old").unwrap();
  let root = tempfile::tempdir().unwrap();
  let name = outside.path().file_name().unwrap().to_string_lossy().into_owned();
  let file = Reviewed { path: format!("../{name}/secret.txt"), revision: String::new() };
  let answer = replace(root.path(), &query("old"), "new", false, &[file], &[]).unwrap();
  assert_eq!(answer["written"], json!([]));
  assert_eq!(fs::read_to_string(outside.path().join("secret.txt")).unwrap(), "old");
}
