//! The adapters of the assistants: what each reads and asks for, and that the process runs through whichever it is given.

use futures::{executor::block_on, StreamExt as _};
use std::path::{Path, PathBuf};
use ws_conversation::{provider, Conversation, Event, Item, Process, Protocol, Request, Start, StreamJsonProtocol, PROVIDERS};

/// The response line is found among the others, its own "default" is left out and earlier models are marked.
#[test]
fn a_response_line_lists_the_models() {
  let lines = provider("claude").unwrap();
  let models = lines.models(include_str!("fixtures/claude_models.jsonl"));
  let names: Vec<_> = models.iter().map(|model| (model.name.as_str(), model.title.as_str(), model.more)).collect();
  assert_eq!(names, [("opus", "Opus 9", false), ("claude-old", "Old", true)]);
  assert_eq!(models[0].efforts, ["low", "max"]);
  assert!(lines.models("not json").is_empty());
}

/// Hidden models and names that are not one word of a command are left out.
#[test]
fn a_catalog_document_lists_what_its_picker_lists() {
  let models = provider("codex").unwrap().models(include_str!("fixtures/codex_models.json"));
  assert_eq!(models.len(), 1);
  assert_eq!((models[0].name.as_str(), models[0].efforts.clone()), ("gpt-test", vec!["low".to_string(), "ultra".to_string()]));
}

/// Each adapter has an id of its own, and only the one with a protocol is shown as a conversation.
#[test]
fn the_adapters_are_found_by_their_ids() {
  for adapter in PROVIDERS {
    assert_eq!(provider(adapter.id()).map(|found| found.id()), Some(adapter.id()));
    assert!(!adapter.usage_arguments().is_empty() && !adapter.effort_arguments("high").is_empty());
  }
  assert!(provider("claude").unwrap().protocol().is_some());
  assert!(provider("codex").unwrap().protocol().is_none());
  assert!(provider("unknown").is_none());
}

/// A protocol of its own: every line is a reply.
#[derive(Debug)]
struct PlainText;

// Only reading is looked at here; what would be written is the line protocol's.
impl Protocol for PlainText {
  fn parse(&self, line: &str) -> Vec<Event> {
    vec![Event::Reply(line.to_string())]
  }
  fn is_heartbeat(&self, line: &str) -> bool {
    line == "ping"
  }
  fn initialize_line(&self) -> String {
    String::new()
  }
  fn user_line(&self, message: &str) -> String {
    message.to_string()
  }
  fn interrupt_line(&self, _: u64) -> String {
    String::new()
  }
  fn allow_line(&self, _: &Request) -> String {
    String::new()
  }
  fn allow_always_line(&self, _: &Request) -> String {
    String::new()
  }
  fn answers_line(&self, _: &Request, _: &[(String, String)]) -> String {
    String::new()
  }
  fn deny_line(&self, _: &Request) -> String {
    String::new()
  }
  fn proceed_line(&self, _: &str) -> String {
    String::new()
  }
  fn reread_line(&self, _: &str, _: &Path) -> String {
    String::new()
  }
  fn session_lost(&self, _: &str) -> bool {
    false
  }
}

/// A stand-in that speaks another protocol is read through that protocol, with nothing else changed.
#[test]
fn a_process_is_read_through_the_protocol_it_is_given() {
  let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/plain_assistant.sh");
  let folder = tempfile::tempdir().unwrap();
  let start = Start {
    program: ("/bin/sh".into(), vec![script.display().to_string()]),
    folder: folder.path().into(),
    environment: Vec::new(),
    relay: None,
    protocol: &PlainText,
  };
  let (mut process, mut events) = Process::start(&start).unwrap();
  process.send(&PlainText.user_line("hello")).unwrap();
  let mut replies = Vec::new();
  block_on(async {
    while let Some(event) = events.next().await {
      match event {
        Event::Line(events, _) => replies.extend(events),
        _ => break,
      }
    }
  });
  assert_eq!(replies, [Event::Reply("you said hello".into())]);
}

/// The cost is what the program reports: a running total of a session, added up over the sessions of a conversation.
#[test]
fn only_reported_costs_are_counted() {
  let mut conversation = Conversation::default();
  let finish = |conversation: &mut Conversation, line: &str| {
    for event in StreamJsonProtocol.parse(line) {
      conversation.apply(event);
    }
  };
  finish(&mut conversation, r#"{"type":"system","subtype":"init","session_id":"a","model":"m"}"#);
  finish(&mut conversation, r#"{"type":"result","duration_ms":1}"#);
  assert_eq!(conversation.reported_cost(), None);
  finish(&mut conversation, r#"{"type":"result","duration_ms":1,"total_cost_usd":0.25}"#);
  finish(&mut conversation, r#"{"type":"result","duration_ms":1,"total_cost_usd":0.5}"#);
  assert_eq!(conversation.reported_cost(), Some(0.5));
  finish(&mut conversation, r#"{"type":"system","subtype":"init","session_id":"b","model":"m"}"#);
  finish(&mut conversation, r#"{"type":"result","duration_ms":1,"total_cost_usd":0.25}"#);
  assert_eq!(conversation.reported_cost(), Some(0.75));
}

/// A session the program no longer has is forgotten, and the transcript says so.
#[test]
fn a_lost_session_is_forgotten() {
  assert!(StreamJsonProtocol.session_lost("No conversation found with session ID: abc"));
  assert!(!StreamJsonProtocol.session_lost("Overloaded"));
  let mut conversation = Conversation { session: Some("abc".into()), session_cost: Some(1.), ..Conversation::default() };
  conversation.forget_session();
  assert_eq!((conversation.session.as_deref(), conversation.reported_cost()), (None, Some(1.)));
  assert!(matches!(conversation.items.last(), Some(Item::Notice { .. })));
}

/// Only what was not allowed is blocked and only what was allowed is added; without either nothing is said.
#[test]
fn tool_servers_are_named_in_the_start_options() {
  let adapter = provider("claude").unwrap();
  let mut added = serde_json::Map::new();
  assert!(adapter.tool_server_arguments(&[], &added).is_empty());
  added.insert("docs".into(), serde_json::json!({ "command": "docs-server" }));
  let arguments = adapter.tool_server_arguments(&["other".into()], &added);
  assert_eq!(arguments[0], "--settings");
  assert_eq!(arguments[1], r#"{"disabledMcpjsonServers":["other"]}"#);
  assert_eq!(arguments[2..], ["--mcp-config".to_string(), r#"{"mcpServers":{"docs":{"command":"docs-server"}}}"#.to_string()]);
}
