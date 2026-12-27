//! What the computer sends and reads, held against `fixtures/wire.json`. The mobile app's tests read the same file, so a field that
//! is renamed, dropped or changes its type on one side fails on the other.

use serde_json::{json, Value};
use ws_conversation::{Conversation, Item, Request, TurnChanges, TurnFile, PLAN_TOOL, QUESTION_TOOL};
use ws_remote::{Method, CAPABILITIES};

/// The answers and requests both apps are tested against.
const WIRE: &str = include_str!("fixtures/wire.json");

/// The shared fixtures.
fn fixtures() -> Value {
  serde_json::from_str(WIRE).unwrap()
}

/// A waiting request of the assistant.
fn request(id: &str, tool: &str, input: Value) -> Request {
  Request { id: id.into(), tool: tool.into(), summary: format!("Use {tool}"), input, suggestions: Value::Null }
}

/// A conversation with every kind of entry and of waiting request, with fixed names and times.
fn conversation() -> Conversation {
  let mut conversation = Conversation::new("/sample".into(), "/sample".into(), "assistant");
  conversation.id = "thread-1".into();
  conversation.title = "Look around".into();
  conversation.updated = 1_700_000_000;
  for item in [
    Item::User { text: "Look around".into(), at: 1_700_000_000 },
    Item::Thought { text: "Where to start".into() },
    Item::Reply { text: "Listing the files.".into(), at: 1_700_000_001 },
    Item::Tool { id: "tool-1".into(), name: "Bash".into(), summary: "ls".into(), output: Some("README.md".into()), failed: false },
    Item::Tool { id: "tool-2".into(), name: "Read".into(), summary: "README.md".into(), output: None, failed: false },
    Item::Worked { milliseconds: 1_200 },
    Item::Notice { text: "A notice".into() },
  ] {
    conversation.items.push(item);
  }
  conversation.writing = "Reading".into();
  conversation.working = true;
  conversation.waiting = vec![
    request("permission-1", "Bash", json!({ "command": "rm notes.txt" })),
    request(
      "question-1",
      QUESTION_TOOL,
      json!({ "questions": [{ "question": "Which?", "multiSelect": true, "options": [{ "label": "A", "description": "The first" }] }] }),
    ),
    request("plan-1", PLAN_TOOL, json!({ "plan": "1. Look" })),
  ];
  let file = TurnFile { path: "README.md".into(), added: 2, removed: 1, ..TurnFile::default() };
  conversation.turn_changes.insert(1_700_000_000, TurnChanges { root: "/sample".into(), files: vec![file] });
  conversation
}

/// The list and the conversation are encoded as the mobile app is tested to read them.
#[test]
fn encodes_what_the_phone_reads() {
  let conversation = conversation();
  let fixtures = fixtures();
  let line = ws_remote::summary(&conversation, &conversation.title, "Sample");
  let overview = ws_remote::overview([("/sample".to_string(), "Sample".to_string())], vec![line]);
  assert_eq!(overview, fixtures["overview"]);
  let detail = ws_remote::detail(&conversation, &conversation.title, &["Then stop".to_string()], "Sample");
  assert_eq!(detail, fixtures["thread"], "{}", serde_json::to_string(&detail).unwrap());
}

/// Every line the mobile app writes is read as a request, a field this computer does not know included, and every method it
/// offers is among them.
#[test]
fn reads_what_the_phone_writes() {
  let fixtures = fixtures();
  let mut read = Vec::new();
  for line in fixtures["requests"].as_array().unwrap() {
    let name = line["method"].as_str().unwrap();
    let mut request = line.as_object().unwrap().clone();
    request.remove("id");
    request.insert("unknown".into(), json!({ "nested": true }));
    assert!(serde_json::from_value::<Method>(Value::Object(request)).is_ok(), "{name}");
    read.push(name);
  }
  read.sort_unstable();
  let mut offered = CAPABILITIES.to_vec();
  offered.sort_unstable();
  assert_eq!(read, offered);
}

/// A request that misses a field or has one of the wrong type is not guessed at.
#[test]
fn refuses_malformed_requests() {
  for request in fixtures()["refused_requests"].as_array().unwrap() {
    assert!(serde_json::from_value::<Method>(request.clone()).is_err(), "{request}");
  }
}
