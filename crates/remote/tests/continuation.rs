//! Handing a conversation between the chat and a terminal: the requests, what refuses them and the answers both sides read.

use serde_json::{json, Value};
use ws_remote::{
  continuation_answer, continuation_revision, session_in_use, terminal_blocked, Blocked, ChatFacts, ContinuationAction, Holder, Method,
};

/// A conversation that nothing stands in the way of.
fn ready() -> ChatFacts {
  ChatFacts { supported: true, session: true, allowed: true, listed: true, ready: true, ..ChatFacts::default() }
}

/// A request names what it does in `action`.
#[test]
fn requests_are_read_by_their_action() {
  let read = |request: Value| serde_json::from_value::<Method>(request).unwrap();
  let request = json!({ "method": "continuation", "action": "to_terminal", "thread": "t", "revision": "r" });
  assert_eq!(read(request), Method::Continuation { action: ContinuationAction::ToTerminal { thread: "t".into(), revision: "r".into() } });
  let request = json!({ "method": "continuation", "action": "find", "project": "/work", "terminal": "7" });
  assert_eq!(read(request), Method::Continuation { action: ContinuationAction::Find { project: "/work".into(), terminal: "7".into() } });
}

/// Every reason on its own refuses the handoff.
#[test]
fn a_chat_moves_only_when_nothing_stands_in_the_way() {
  assert_eq!(ready().blocked(), None);
  let cases = [
    (ChatFacts { supported: false, session: false, ..ready() }, Blocked::Unsupported),
    (ChatFacts { session: false, ..ready() }, Blocked::NoSession),
    (ChatFacts { allowed: false, ..ready() }, Blocked::TerminalsOff),
    (ChatFacts { listed: false, ..ready() }, Blocked::Unlisted),
    (ChatFacts { busy: true, ..ready() }, Blocked::Busy),
    (ChatFacts { elsewhere: true, busy: true, ..ready() }, Blocked::Elsewhere),
    (ChatFacts { needs_permission: true, ..ready() }, Blocked::NeedsPermission),
    (ChatFacts { ready: false, ..ready() }, Blocked::NotReady),
    (ChatFacts { shared_session: true, ..ready() }, Blocked::Ambiguous),
  ];
  for (facts, reason) in cases {
    assert_eq!(facts.blocked(), Some(reason), "{facts:?}");
  }
}

/// Silence is not taken for rest.
#[test]
fn a_terminal_is_closed_only_when_its_program_says_it_rests() {
  assert_eq!(terminal_blocked(true, Some(false), false), None);
  assert_eq!(terminal_blocked(false, Some(false), false), Some(Blocked::TerminalsOff));
  assert_eq!(terminal_blocked(true, Some(true), false), Some(Blocked::TerminalBusy));
  assert_eq!(terminal_blocked(true, Some(false), true), Some(Blocked::TerminalBusy));
  assert_eq!(terminal_blocked(true, None, false), Some(Blocked::TerminalUnknown));
}

/// The app's own chat processes do not count, and a longer name is another session.
#[test]
fn another_process_with_the_session_is_found() {
  let processes = "claude -p --input-format stream-json --resume abc\n/usr/bin/vim abc.txt\n";
  assert!(!session_in_use(processes, "abc"));
  assert!(session_in_use("claude --resume abc --model opus", "abc"));
  assert!(session_in_use("claude --resume=abc", "abc"));
  assert!(session_in_use("node /opt/codex resume abc", "abc"));
  assert!(!session_in_use("codex resume abcd", "abc"));
  assert!(!session_in_use("codex resume abc", ""));
}

/// The fixture is also decoded by the phone's tests.
#[test]
fn answers_are_those_the_phone_reads() {
  let fixture: Value = serde_json::from_str(include_str!("fixtures/continuation.json")).unwrap();
  let named = |name: &str| {
    let mut expected = fixture[name].clone();
    if expected.get("revision").is_some() {
      expected["revision"] = continuation_revision("seen").into();
    }
    expected
  };
  assert_eq!(continuation_answer("Claude Code", &Holder::Chat, None, "seen"), named("chat"));
  let holder = Holder::Terminal { project: "/work".into(), terminal: "7".into() };
  assert_eq!(continuation_answer("Claude Code", &holder, None, "seen"), named("terminal"));
  let refused = continuation_answer("OpenCode", &Holder::Chat, Some((Blocked::Unsupported, "Not here.")), "seen");
  assert_eq!(refused, named("refused"));
}
