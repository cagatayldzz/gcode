//! A followed terminal is sent once and then only the rows that changed.

// A client of the server, shared with the other tests.
#[path = "support/client.rs"]
mod client;

use client::Client;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use ws_remote::{Identity, Method, Server, Signal};

/// One terminal that the test writes to.
#[derive(Clone, Default)]
struct Terminal {
  rows: Arc<Mutex<Vec<Value>>>,
  signal: Arc<Mutex<Option<Signal>>>,
}

// Writing to it.
impl Terminal {
  /// Replaces the rows and tells whoever follows.
  fn show(&self, rows: &[&str]) {
    *self.rows.lock().unwrap() = rows.iter().map(|row| json!([[row, null, null, 0]])).collect();
    if let Some(signal) = self.signal.lock().unwrap().as_ref() {
      signal.raise();
    }
  }
}

/// The texts of the rows of an edit.
fn added(change: &Value) -> Vec<&str> {
  change["rows"]["add"].as_array().unwrap().iter().map(|row| row[0][0].as_str().unwrap()).collect()
}

/// Output that scrolls is sent as the rows to drop, keep and add, and a phone that comes back with its cursor is told that
/// nothing changed instead of being sent the terminal again.
#[test]
fn sends_only_the_rows_that_changed() {
  let identity = Identity::generate(0).unwrap();
  let terminal = Terminal::default();
  terminal.show(&["one", "two", "three"]);
  let served = terminal.clone();
  let server = Server::start(&identity, "Test".into(), move |call| {
    let Method::Console { history, .. } = call.method else { return };
    assert_eq!(history, 5);
    if let Some(signal) = call.changes {
      *served.signal.lock().unwrap() = Some(signal);
    }
    let _ = call.reply.send(Ok(json!({ "rows": *served.rows.lock().unwrap(), "title": "sh" })));
  })
  .unwrap();
  let follow = json!({ "id": 2, "method": "console", "project": "", "terminal": "1", "history": 5 });
  let connect = || {
    let mut client = Client::connect(server.port());
    client.ask(json!({ "id": 1, "method": "hello", "token": identity.token }));
    client
  };

  let mut phone = connect();
  let first = phone.ask(follow.clone());
  assert_eq!(first["ok"]["rows"].as_array().unwrap().len(), 3);
  terminal.show(&["two", "three", "four"]);
  let change = phone.read()["change"].clone();
  assert_eq!(change["from"], first["revision"]);
  assert_eq!((&change["rows"]["drop"], &change["rows"]["keep"]), (&json!(1), &json!(2)));
  assert_eq!(added(&change), ["four"]);
  assert!(change.get("title").is_none());
  // The last row is written again, as a progress line is.
  terminal.show(&["two", "three", "five"]);
  let again = phone.read()["change"].clone();
  assert_eq!((&again["rows"]["drop"], &again["rows"]["keep"]), (&json!(0), &json!(2)));
  assert_eq!(added(&again), ["five"]);
  drop(phone);

  let mut returned = follow;
  returned["known"] = again["cursor"].clone();
  assert_eq!(connect().ask(returned), json!({ "id": 2, "unchanged": true }));
}
