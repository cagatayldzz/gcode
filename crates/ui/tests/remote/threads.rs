//! What a paired phone does to organize conversations, against a real window and a stand-in assistant: a queued message is
//! changed by its name and turned away once it is gone, archiving and pinning show on both sides, a search finds archived
//! conversations, a branch leaves its source alone and names it, and an old message is only asked again as it was seen.

use gpui_kit::{AppContext, TestAppContext};
use serde_json::{json, Value};
use std::{
  fs,
  path::Path,
  time::{Duration, Instant},
};
use ws_remote::Method;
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

/// Waits for the stand-in, which answers from a process of its own.
fn wait(cx: &mut TestAppContext, what: &str, mut done: impl FnMut(&mut TestAppContext) -> bool) {
  let until = Instant::now() + Duration::from_secs(20);
  while !done(cx) {
    assert!(Instant::now() < until, "timed out waiting for {what}");
    std::thread::sleep(Duration::from_millis(20));
    draw(cx);
  }
}

/// The detail of a conversation as the phone reads it.
fn detail(cx: &mut TestAppContext, thread: &str) -> Value {
  ask(cx, Method::Thread { thread: thread.into() }).expect("the conversation")
}

/// The ids of the listed conversations.
fn listed(cx: &mut TestAppContext) -> Vec<String> {
  let overview = ask(cx, Method::Overview).unwrap();
  overview["threads"].as_array().unwrap().iter().map(|thread| thread["id"].as_str().unwrap().to_string()).collect()
}

/// The whole flow of organizing from a phone.
#[gpui_kit::test]
fn a_phone_organizes_conversations_and_the_queue(cx: &mut TestAppContext) {
  let _turn = crate::turn();
  let dir = tempfile::tempdir().expect("create a data directory");
  let root = dir.path();
  std::env::set_var(ws_product::env_name("DATA_DIR"), root);
  let project = root.join("project");
  fs::create_dir(&project).unwrap();
  fs::write(root.join("projects.json"), json!({ "projects": [{ "path": project, "listed": true }], "active": project }).to_string()).unwrap();
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_turns.sh");
  preferences.agents.providers.insert("claude".into(), ws_storage::AgentProvider { command: program.display().to_string(), ..Default::default() });
  preferences.agents.providers.insert("codex".into(), ws_storage::AgentProvider { disabled: true, ..Default::default() });
  preferences.save(&root.join("preferences.json")).unwrap();
  let mut trust = ws_storage::Trust::default();
  trust.trust(&project.canonicalize().unwrap());
  trust.save(&root.join("trust.json")).unwrap();
  cx.executor().allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);
  let project = project.to_string_lossy().into_owned();

  // A turn that runs until it is stopped, with two messages behind it.
  let started = ask(cx, Method::Start { project, text: "hold".into(), choice: None }).expect("a new conversation");
  let thread = started["thread"].as_str().unwrap().to_string();
  wait(cx, "the turn", |cx| detail(cx, &thread)["working"] == true);
  for text in ["first", "second"] {
    ask(cx, Method::Send { thread: thread.clone(), text: text.into() }).unwrap();
  }
  let queue = detail(cx, &thread)["queue"].clone();
  let (first, second) = (queue[0]["id"].as_str().unwrap().to_string(), queue[1]["id"].as_str().unwrap().to_string());
  assert_ne!(first, second);

  // Changes go to the message that was named, and one that is gone is turned away.
  ask(cx, Method::EditQueued { thread: thread.clone(), message: second.clone(), text: "changed".into() }).unwrap();
  ask(cx, Method::CancelQueued { thread: thread.clone(), message: first.clone() }).unwrap();
  assert_eq!(detail(cx, &thread)["queue"], json!([{ "id": second, "text": "changed" }]));
  assert_eq!(detail(cx, &thread)["queued"], json!(["changed"]));
  assert!(ask(cx, Method::EditQueued { thread: thread.clone(), message: first.clone(), text: "late".into() }).is_err());
  assert!(ask(cx, Method::CancelQueued { thread: thread.clone(), message: first }).is_err());

  // Asking again waits for the turn to end, and names the message as it was seen.
  let said = detail(cx, &thread)["items"][0].clone();
  let (position, at) = (said["position"].as_u64().unwrap() as usize, said["at"].as_u64().unwrap());
  assert!(ask(cx, Method::Regenerate { thread: thread.clone(), position, at }).is_err());
  ask(cx, Method::Stop { thread: thread.clone() }).unwrap();
  wait(cx, "the turn to end", |cx| detail(cx, &thread)["working"] == false);
  assert!(ask(cx, Method::Regenerate { thread: thread.clone(), position, at: at + 1 }).is_err());

  // Pinning and archiving show in the list, and the archive is searched.
  ask(cx, Method::Organize { thread: thread.clone(), pinned: None, archived: Some(true) }).unwrap();
  assert!(!listed(cx).contains(&thread));
  assert_eq!(detail(cx, &thread)["summary"]["archived"], true);
  let archive = ask(cx, Method::FindThreads { query: String::new(), archived: true }).unwrap();
  assert_eq!(archive["threads"][0]["id"], thread.as_str());
  assert_eq!(archive["threads"][0]["pinned"], false, "what is set aside stands at no top, as on the computer");
  let without = ask(cx, Method::FindThreads { query: "hold".into(), archived: false }).unwrap();
  assert_eq!(without["threads"], json!([]));
  let with = ask(cx, Method::FindThreads { query: "HOLD".into(), archived: true }).unwrap();
  assert_eq!(with["threads"][0]["id"], thread.as_str());
  ask(cx, Method::Organize { thread: thread.clone(), pinned: None, archived: Some(false) }).unwrap();
  assert!(listed(cx).contains(&thread));
  ask(cx, Method::Organize { thread: thread.clone(), pinned: Some(true), archived: None }).unwrap();
  assert_eq!(detail(cx, &thread)["summary"]["pinned"], true);

  // A branch is a conversation of its own that names where it came from; the source keeps what it had.
  let before = detail(cx, &thread)["items"].clone();
  let branched = ask(cx, Method::Branch { thread: thread.clone(), text: "go on".into() }).unwrap();
  let branch = branched["thread"].as_str().unwrap().to_string();
  assert_ne!(branch, thread);
  assert_eq!(detail(cx, &thread)["items"], before);
  assert_eq!(ask(cx, Method::Lineage { thread: branch.clone() }).unwrap()["parent"]["id"], thread.as_str());
  let origin = ask(cx, Method::Lineage { thread: thread.clone() }).unwrap();
  assert_eq!(origin["parent"], Value::Null);
  assert_eq!(origin["children"][0]["id"], branch.as_str());
  assert!(ask(cx, Method::Lineage { thread: "gone".into() }).is_err());
}
