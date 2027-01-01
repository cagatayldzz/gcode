//! Parallel work as a phone sees it, against a real window and a stand-in assistant: a turn under way is listed with where it
//! works, a merge is refused while the switch is off or there is nothing reviewed to merge, and a review of a conversation
//! without a branch says why.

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

/// The listing, review and refused merge of a turn under way.
#[gpui_kit::test]
fn a_phone_sees_a_worker_and_cannot_merge_unreviewed_work(cx: &mut TestAppContext) {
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
  assert_eq!(ask(cx, Method::Tasks { before: None }).unwrap()["threads"], json!([]));

  let started = ask(cx, Method::Start { project, text: "hold".into(), choice: None }).expect("a new conversation");
  let thread = started["thread"].as_str().unwrap().to_string();
  let until = Instant::now() + Duration::from_secs(20);
  let listed = loop {
    let listed = ask(cx, Method::Tasks { before: None }).unwrap();
    if listed["threads"][0]["status"] == "working" {
      break listed;
    }
    assert!(Instant::now() < until, "timed out waiting for the turn");
    std::thread::sleep(Duration::from_millis(20));
  };
  let line = &listed["threads"][0];
  assert_eq!(line["id"], thread.as_str());
  assert_eq!(line["workspace"]["kind"], "project");
  assert_eq!(line["writers"], 0);
  assert_eq!(listed["merge"], false);

  let review = ask(cx, Method::TaskReview { thread: thread.clone(), file: None }).unwrap();
  assert_eq!(review["revision"], Value::Null);
  assert!(review["blocked"].as_str().unwrap().contains("Settings"), "{review}");
  let refused = ask(cx, Method::TaskMerge { thread: thread.clone(), revision: "0".repeat(40) }).unwrap_err();
  assert!(refused.contains("Settings"), "{refused}");
  assert!(ask(cx, Method::TaskMerge { thread: "other".into(), revision: "0".repeat(40) }).is_err());
  ask(cx, Method::Stop { thread }).unwrap();
}
