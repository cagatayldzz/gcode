//! The adapters of the assistants: what each reads and asks for, and that the process runs through whichever it is given.

use futures::{executor::block_on, StreamExt as _};
use std::path::{Path, PathBuf};
use ws_conversation::{
  provider, AppServerProtocol, Conversation, Event, Item, Opening, Process, Protocol, Request, Start, StreamJsonProtocol, Submission,
  SubmissionState, PROVIDERS, QUESTION_TOOL,
};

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

/// Each adapter has an id of its own, and both built-in ones are shown as conversations.
#[test]
fn the_adapters_are_found_by_their_ids() {
  for adapter in PROVIDERS {
    assert_eq!(provider(adapter.id()).map(|found| found.id()), Some(adapter.id()));
    assert!(!adapter.usage_arguments().is_empty() && !adapter.effort_arguments("high").is_empty());
  }
  assert!(provider("claude").unwrap().protocol().is_some());
  assert!(provider("codex").unwrap().protocol().is_some());
  assert!(provider("unknown").is_none());
}

/// The chosen model is asked for, and each program has its own default without one.
#[test]
fn a_commit_message_is_written_with_the_chosen_model() {
  let asked = |id: &str, model: Option<&str>| {
    let words = provider(id).unwrap().writing_arguments("rules", model).unwrap();
    words.iter().skip_while(|word| *word != "--model").nth(1).cloned()
  };
  for id in ["claude", "codex"] {
    assert_eq!(asked(id, Some("a-model")).as_deref(), Some("a-model"));
  }
  assert_eq!(asked("claude", None).as_deref(), Some("haiku"));
  assert_eq!(asked("codex", None), None);
  // The request is read from the input, which stays the last word.
  assert_eq!(provider("codex").unwrap().writing_arguments("", Some("a-model")).unwrap().last().map(String::as_str), Some("-"));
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
  fn user_line(&self, message: &str, _: &str) -> String {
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
  process.send(&PlainText.user_line("hello", "s1")).unwrap();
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

/// The options of a terminal become settings of the thread, and the project's own configuration is never trusted.
#[test]
fn an_app_server_is_opened_with_the_chosen_settings() {
  let folder = tempfile::tempdir().unwrap();
  let words = ["app-server", "--model", "m", "--sandbox", "workspace-write", "--ask-for-approval", "on-request", "-c", "model_reasoning_effort=high"];
  let arguments = words.map(str::to_owned).to_vec();
  let opening = Opening { folder: folder.path(), project: folder.path(), session: Some("abc") };
  let (kept, lines) = AppServerProtocol.launch(arguments, &opening);
  assert_eq!(kept, ["app-server"]);
  let thread: serde_json::Value = serde_json::from_str(lines.last().unwrap()).unwrap();
  assert_eq!(thread["method"], "thread/resume");
  assert_eq!(thread["params"]["threadId"], "abc");
  assert_eq!(thread["params"]["model"], "m");
  assert_eq!(thread["params"]["approvalPolicy"], "on-request");
  assert_eq!(thread["params"]["config"]["model_reasoning_effort"], "high");
  assert_eq!(thread["params"]["config"]["projects"][folder.path().to_str().unwrap()]["trust_level"], "untrusted");
}

/// A message and an interrupt are addressed to the thread and the turn once those are known.
#[test]
fn an_app_server_line_is_addressed_when_it_is_written() {
  let protocol = AppServerProtocol;
  assert_eq!(protocol.address(protocol.user_line("hi", "s1"), None, None), None);
  let line = protocol.address(protocol.user_line("hi", "s1"), Some("abc"), None).unwrap();
  assert!(line.contains(r#""threadId":"abc""#));
  assert_eq!(protocol.address(protocol.interrupt_line(1), Some("abc"), None), None);
  assert!(protocol.address(protocol.interrupt_line(1), Some("abc"), Some("t")).unwrap().contains(r#""turnId":"t""#));
}

/// A message carries the name of its submission, by which the answer and the history are matched to it.
#[test]
fn an_app_server_submission_is_confirmed_and_looked_up_by_its_name() {
  let protocol = AppServerProtocol;
  let line: serde_json::Value = serde_json::from_str(&protocol.user_line("hi", "s1")).unwrap();
  assert_eq!(line["params"]["clientUserMessageId"], "s1");
  let accepted = protocol.parse(r#"{"id":"turn-s1","result":{"turn":{"id":"t"}}}"#);
  assert_eq!(accepted, [Event::Accepted { submission: "s1".into(), turn: Some("t".into()) }]);
  let refused = protocol.parse(r#"{"id":"turn-s1","error":{"code":1,"message":"no"}}"#);
  assert!(matches!(refused.as_slice(), [Event::Finished { error: Some(_), .. }]));
  let asked = protocol.address(protocol.lookup_line("s1").unwrap(), Some("abc"), None).unwrap();
  assert!(asked.contains(r#""threadId":"abc""#));
  let history = r#"{"id":"lookup-s1","result":{"data":[{"items":[{"type":"userMessage","clientId":"s1"}]}]}}"#;
  assert_eq!(protocol.parse(history), [Event::LookedUp { submission: "s1".into(), found: true }]);
  let none = r#"{"id":"lookup-s1","result":{"data":[]}}"#;
  assert_eq!(protocol.parse(none), [Event::LookedUp { submission: "s1".into(), found: false }]);
}

/// A turn that ends takes its submission with it; one that was written and never confirmed stays as unsure.
#[test]
fn a_submission_is_unsure_only_when_nothing_confirmed_it() {
  let after = |state, events: &[Event]| {
    let mut conversation = Conversation::default();
    conversation.said("hi");
    conversation.submission = Some(Submission { state, ..Submission::new("hi") });
    events.iter().for_each(|event| conversation.apply(event.clone()));
    conversation.submission.map(|submission| submission.state)
  };
  let closed = Event::Closed(String::new());
  assert_eq!(after(SubmissionState::Dispatched, std::slice::from_ref(&closed)), Some(SubmissionState::Uncertain));
  assert_eq!(after(SubmissionState::Dispatched, &[Event::Turn("t".into()), closed.clone()]), None);
  assert_eq!(after(SubmissionState::Pending, std::slice::from_ref(&closed)), None);
  let finished = Event::Finished { milliseconds: 0, window: None, error: Some("no".into()), cost: None };
  assert_eq!(after(SubmissionState::Dispatched, std::slice::from_ref(&finished)), None);
  assert_eq!(after(SubmissionState::Uncertain, &[closed]), Some(SubmissionState::Uncertain));
  // A late answer about another message confirms nothing.
  let stale = Event::Accepted { submission: "earlier".into(), turn: None };
  assert_eq!(after(SubmissionState::Dispatched, &[stale]), Some(SubmissionState::Dispatched));
  // Whether a turn runs is not saved, so one read after a restart is unsure whatever it had noted.
  for state in [SubmissionState::Pending, SubmissionState::Dispatched] {
    let mut conversation = Conversation::default();
    conversation.said("hi");
    conversation.submission = Some(Submission { state, ..Submission::new("hi") });
    let saved = serde_json::to_string(&conversation).unwrap();
    assert!(conversation.unconfirmed().is_none());
    assert!(serde_json::from_str::<Conversation>(&saved).unwrap().unconfirmed().is_some());
  }
}

/// The session, the reply, the tools, the context and the end of a turn are read; a lost session is told apart.
#[test]
fn app_server_lines_are_read_as_events() {
  let parse = |line: &str| AppServerProtocol.parse(line);
  assert_eq!(parse(r#"{"id":"thread","result":{"thread":{"id":"abc"},"model":"m"}}"#), [Event::Started { session: "abc".into(), model: "m".into() }]);
  assert_eq!(parse(r#"{"method":"turn/started","params":{"turn":{"id":"t"}}}"#), [Event::Turn("t".into())]);
  let item = r#"{"method":"item/started","params":{"item":{"type":"fileChange","id":"i","changes":[{"path":"/a","kind":{"type":"add"}}]}}}"#;
  assert_eq!(parse(item), [Event::Tool { id: "i:0".into(), name: "Write".into(), summary: "/a".into() }]);
  let usage = r#"{"method":"thread/tokenUsage/updated","params":{"tokenUsage":{"last":{"totalTokens":5},"modelContextWindow":9}}}"#;
  assert_eq!(parse(usage), [Event::Context(5), Event::Window(9)]);
  let done = r#"{"method":"turn/completed","params":{"turn":{"status":"failed","durationMs":3,"error":{"message":"no"}}}}"#;
  assert_eq!(parse(done), [Event::Finished { milliseconds: 3, window: None, error: Some("no".into()), cost: None }]);
  // An interrupted turn has no error, so it is told apart from a completed one before its end.
  let ended = |status: &str| parse(&format!(r#"{{"method":"turn/completed","params":{{"turn":{{"status":"{status}"}}}}}}"#));
  let finished = Event::Finished { milliseconds: 0, window: None, error: None, cost: None };
  assert_eq!(ended("completed"), std::slice::from_ref(&finished));
  assert_eq!(ended("interrupted"), [Event::Interrupted, finished]);
  let lost = parse(r#"{"id":"thread","error":{"code":-32600,"message":"no rollout found for thread id abc"}}"#);
  assert!(matches!(lost.as_slice(), [Event::Finished { error: Some(error), .. }] if AppServerProtocol.session_lost(error)));
}

/// A request is answered under the id it came with, and a question by the id of each question.
#[test]
fn app_server_requests_are_answered() {
  let request = |line: &str| match AppServerProtocol.parse(line).as_slice() {
    [Event::Permission(request)] => request.clone(),
    other => panic!("not a request: {other:?}"),
  };
  let command = request(r#"{"id":7,"method":"item/commandExecution/requestApproval","params":{"command":"ls"}}"#);
  assert_eq!((command.tool.as_str(), command.summary.as_str()), ("Bash", "ls"));
  assert_eq!(AppServerProtocol.allow_line(&command), r#"{"id":7,"result":{"decision":"accept"}}"#);
  assert_eq!(AppServerProtocol.deny_line(&command), r#"{"id":7,"result":{"decision":"decline"}}"#);
  let question =
    request(r#"{"id":"q","method":"item/tool/requestUserInput","params":{"questions":[{"id":"one","question":"Which?","header":"h"}]}}"#);
  assert_eq!(question.tool, QUESTION_TOOL);
  let answer = AppServerProtocol.answers_line(&question, &[("Which?".into(), "this".into())]);
  assert_eq!(answer, r#"{"id":"q","result":{"answers":{"one":{"answers":["this"]}}}}"#);
}

/// An app server is given the allowed servers under its own names for their fields.
#[test]
fn an_app_server_is_given_the_allowed_tool_servers() {
  let adapter = provider("codex").unwrap();
  let mut added = serde_json::Map::new();
  assert!(!adapter.reads_project_servers() && adapter.tool_server_arguments(&["other".into()], &added).is_empty());
  added.insert("docs".into(), serde_json::json!({ "type": "http", "url": "https://example.invalid", "headers": { "a": "b" } }));
  let arguments = adapter.tool_server_arguments(&[], &added);
  // Compared as values: the order of the keys depends on which `serde_json` features the other packages in the build turn on.
  let given: serde_json::Value = serde_json::from_str(&arguments[1]).unwrap();
  assert_eq!(given, serde_json::json!({ "docs": { "http_headers": { "a": "b" }, "url": "https://example.invalid" } }));
}

#[test]
fn only_the_stream_json_assistant_asks_for_its_artifact_tools() {
  assert_eq!(provider("claude").unwrap().conversation_environment(), [("CLAUDE_CODE_ARTIFACT", "1")]);
  assert!(provider("codex").unwrap().conversation_environment().is_empty());
}
