//! A paired phone moves a conversation to a terminal and back, against a real window and a stand-in assistant: nothing without
//! the terminal switch, one process writes at a time, a repeated request starts nothing and nothing is asked of the model.

use gpui_kit::{AppContext, TestAppContext};
use serde_json::{json, Value};
use std::{
  fs,
  path::Path,
  time::{Duration, Instant},
};
use ws_remote::{ContinuationAction, Identity, Method, Typed};
use ws_storage::Profile;

/// Draws every window and lets the work that follows from it run.
fn draw(cx: &mut TestAppContext) {
  cx.run_until_parked();
  for handle in cx.windows() {
    cx.update_window(handle, |_, window, cx| drop(window.draw(cx))).expect("draw the window");
  }
  cx.run_until_parked();
}

/// Answers a request of the phone.
fn ask(cx: &mut TestAppContext, method: Method) -> Result<Value, String> {
  let answer = cx.update(|cx| ws_ui::answer_remote(method, cx));
  draw(cx);
  answer
}

/// One request about where the conversation goes on.
fn go(cx: &mut TestAppContext, action: ContinuationAction) -> Result<Value, String> {
  ask(cx, Method::Continuation { action })
}

/// Looks at the conversation until `ready` holds for the answer.
fn until(cx: &mut TestAppContext, thread: &str, ready: impl Fn(&Value) -> bool) -> Value {
  let deadline = Instant::now() + Duration::from_secs(30);
  loop {
    draw(cx);
    let answer = go(cx, ContinuationAction::Look { thread: thread.to_string() });
    if let Ok(answer) = &answer {
      if ready(answer) {
        return answer.clone();
      }
    }
    assert!(Instant::now() < deadline, "timed out: {answer:?}");
    std::thread::sleep(Duration::from_millis(30));
  }
}

/// How many messages the assistant was given.
fn asked(folder: &Path) -> usize {
  fs::read_to_string(folder.join("sent.log")).map_or(0, |text| text.lines().count())
}

/// The whole way to a terminal and back.
#[gpui_kit::test]
fn a_phone_moves_a_conversation_to_a_terminal_and_back(cx: &mut TestAppContext) {
  let _turn = crate::turn();
  let dir = tempfile::tempdir().expect("create a data directory");
  let root = dir.path().canonicalize().unwrap();
  std::env::set_var(ws_product::env_name("DATA_DIR"), &root);
  std::env::set_var("SHELL", "/bin/sh");
  let project = root.join("project");
  fs::create_dir(&project).unwrap();
  fs::write(root.join("projects.json"), json!({ "projects": [{ "path": project, "listed": true }], "active": project }).to_string()).unwrap();
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_resume.sh");
  preferences.agents.providers.insert("claude".into(), ws_storage::AgentProvider { command: program.display().to_string(), ..Default::default() });
  preferences.agents.providers.insert("codex".into(), ws_storage::AgentProvider { disabled: true, ..Default::default() });
  preferences.save(&root.join("preferences.json")).unwrap();
  let mut trust = ws_storage::Trust::default();
  trust.trust(&project);
  trust.save(&root.join("trust.json")).unwrap();
  cx.executor().allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
    ws_ui::enable_remote_access(cx);
  });
  draw(cx);
  let path = project.to_string_lossy().into_owned();
  let started = ask(cx, Method::Start { project: path.clone(), text: "hello".into(), choice: None }).expect("a new conversation");
  let thread = started["thread"].as_str().unwrap().to_string();

  // Without the switch for terminals nothing changes hands.
  let off = until(cx, &thread, |seen| seen["reason"]["code"] == "terminals_off");
  assert_eq!((&off["holder"], &off["revision"]), (&Value::from("chat"), &Value::Null));
  let mut identity = Identity::generate(0).unwrap();
  identity.terminals = true;
  let name = if cfg!(debug_assertions) { "remote-dev.json" } else { "remote.json" };
  identity.save(&root.join(name)).unwrap();
  cx.update(ws_ui::enable_remote_access);
  draw(cx);

  let ready = until(cx, &thread, |seen| !seen["revision"].is_null());
  let revision = ready["revision"].as_str().unwrap().to_string();
  let shells = |cx: &mut TestAppContext| ask(cx, Method::Shells { project: path.clone() }).unwrap()["terminals"].as_array().unwrap().len();
  let before = shells(cx);
  let to_terminal = |revision: &str| ContinuationAction::ToTerminal { thread: thread.clone(), revision: revision.to_string() };
  assert!(go(cx, to_terminal("old")).is_err());
  assert_eq!(shells(cx), before);
  let moved = go(cx, to_terminal(&revision)).unwrap();
  let terminal = moved["terminal"]["id"].as_str().unwrap().to_string();
  // Sent again after a lost answer, it is the same terminal.
  assert_eq!(go(cx, to_terminal(&revision)).unwrap(), moved);
  assert_eq!(shells(cx), before + 1);

  // The terminal is now the only writer.
  assert!(ask(cx, Method::Send { thread: thread.clone(), text: "meanwhile".into() }).is_err());
  let found = go(cx, ContinuationAction::Find { project: path.clone(), terminal: terminal.clone() }).unwrap();
  assert_eq!(found["thread"], thread.as_str());
  let unknown = go(cx, ContinuationAction::Find { project: path.clone(), terminal: "0".into() }).unwrap();
  assert_eq!(unknown["reason"]["code"], "unidentified");

  let held = until(cx, &thread, |seen| !seen["revision"].is_null());
  assert_eq!((&held["holder"], &held["terminal"]["id"]), (&Value::from("terminal"), &Value::from(terminal.clone())));
  let resumed = fs::read_to_string(project.join("resume.log")).unwrap();
  assert!(resumed.starts_with("--resume s1 "), "{resumed}");
  assert_eq!(asked(&project), 1, "moving asks nothing of the model");

  // A program at work is not ended from the phone.
  let type_line = |cx: &mut TestAppContext, line: &str| {
    let typed = Typed { text: Some(line.into()), key: Some("enter".into()), ..Typed::default() };
    ask(cx, Method::ShellInput { project: path.clone(), terminal: terminal.clone(), typed }).unwrap();
  };
  type_line(cx, "work");
  until(cx, &thread, |seen| seen["reason"]["code"] == "terminal_busy");
  let held_revision = held["revision"].as_str().unwrap().to_string();
  let to_chat = ContinuationAction::ToChat { thread: thread.clone(), revision: held_revision };
  assert!(go(cx, to_chat.clone()).is_err());
  type_line(cx, "rest");
  until(cx, &thread, |seen| !seen["revision"].is_null());

  go(cx, to_chat.clone()).unwrap();
  // Asked again, nothing is left to do.
  go(cx, to_chat).unwrap();
  assert_eq!(shells(cx), before);
  until(cx, &thread, |seen| seen["holder"] == "chat" && !seen["revision"].is_null());
  ask(cx, Method::Send { thread: thread.clone(), text: "again".into() }).unwrap();
  let deadline = Instant::now() + Duration::from_secs(30);
  while asked(&project) < 2 {
    draw(cx);
    assert!(Instant::now() < deadline, "the chat did not go on");
    std::thread::sleep(Duration::from_millis(30));
  }
}
