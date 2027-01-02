//! A conversation started from the phone, against a real window and a stand-in assistant: each one runs with what was picked
//! for it, keeps that with its next message, the choices of the app stay as they are and a choice that is no longer offered is
//! refused without starting anything.

use gpui_kit::{AppContext, TestAppContext};
use serde_json::{json, Value};
use std::{
  fs,
  path::Path,
  time::{Duration, Instant},
};
use ws_remote::{Method, StartChoice};
use ws_storage::{AgentAccount, AgentProvider, Profile};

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

/// Draws until `done` holds; the stand-in answers from a process of its own.
fn wait(cx: &mut TestAppContext, what: &str, mut done: impl FnMut(&mut TestAppContext) -> bool) {
  let until = Instant::now() + Duration::from_secs(20);
  while !done(cx) {
    assert!(Instant::now() < until, "waited for {what}");
    std::thread::sleep(Duration::from_millis(20));
    draw(cx);
  }
}

/// What the processes started in the project noted about themselves.
fn starts(project: &Path) -> Vec<Vec<String>> {
  let notes = fs::read_dir(project).unwrap().flatten().filter(|entry| entry.file_name().to_string_lossy().starts_with("started."));
  notes.map(|entry| fs::read_to_string(entry.path()).unwrap().lines().map(str::to_string).collect()).collect()
}

/// The value that follows an option.
fn option<'a>(start: &'a [String], name: &str) -> Option<&'a str> {
  start.iter().position(|word| word == name).and_then(|at| start.get(at + 1)).map(String::as_str)
}

/// Two chats with different picks run as picked, the computer's defaults stay, and stale picks are refused.
#[gpui_kit::test]
fn a_phone_starts_conversations_with_what_it_picked(cx: &mut TestAppContext) {
  let _turn = crate::turn();
  let data = tempfile::tempdir().expect("create a data directory");
  let root = data.path().canonicalize().unwrap();
  std::env::set_var(ws_product::env_name("DATA_DIR"), &root);
  // The own sign-in is looked up here, never in that of whoever runs the test.
  std::env::set_var("CLAUDE_CONFIG_DIR", root.join("own-sign-in"));
  let project = root.join("project");
  fs::create_dir(&project).unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project.clone());
  projects.save(&root.join("projects.json")).unwrap();
  let mut trust = ws_storage::Trust::default();
  trust.trust(&project);
  trust.save(&Profile::default_profile().trust_path()).unwrap();
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  preferences.agents.mode = "Ask".into();
  let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_starts.sh");
  let claude = AgentProvider { command: program.display().to_string(), model: "opus".into(), effort: "High".into(), ..Default::default() };
  preferences.agents.providers.insert("claude".into(), claude);
  preferences.agents.providers.insert("codex".into(), AgentProvider { disabled: true, ..Default::default() });
  preferences.agents.accounts.push(AgentAccount { id: "second".into(), agent: "claude".into(), name: "Work".into() });
  preferences.save(&root.join("preferences.json")).unwrap();
  cx.executor().allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);
  let path = project.to_string_lossy().into_owned();
  let defaults_before = ws_storage::Preferences::load(&root.join("preferences.json")).agents;

  // The phone is told the defaults and why something cannot be picked.
  let options = ask(cx, Method::StartOptions { project: path.clone() }).unwrap();
  assert_eq!(options["blocked"], Value::Null);
  assert_eq!(options["assistant"], "claude");
  let of = |id: &str| options["assistants"].as_array().unwrap().iter().find(|one| one["id"] == id).unwrap().clone();
  assert_eq!(of("claude")["defaults"], json!({ "assistant": "claude", "account": "", "model": "Opus", "effort": "High", "mode": "Ask" }));
  assert_eq!(of("claude")["accounts"].as_array().unwrap().len(), 2);
  assert!(of("codex")["disabled"].as_str().unwrap().contains("settings"));
  assert!(of("opencode")["disabled"].as_str().unwrap().contains("terminal"));
  let full = of("claude")["modes"].as_array().unwrap().iter().find(|mode| mode["name"] == "Full").unwrap().clone();
  assert!(full["disabled"].is_string());

  let picked = StartChoice {
    assistant: "claude".into(),
    account: "second".into(),
    model: Some("Sonnet".into()),
    effort: Some("Low".into()),
    mode: Some("Plan".into()),
  };
  let start = |choice: Option<StartChoice>| Method::Start { project: path.clone(), text: "Look around".into(), choice };

  // Choices that are not offered start nothing and say which part it was.
  for (choice, word) in [
    (StartChoice { assistant: "gone".into(), ..picked.clone() }, "assistant"),
    (StartChoice { assistant: "codex".into(), ..picked.clone() }, "settings"),
    (StartChoice { account: "gone".into(), ..picked.clone() }, "account"),
    (StartChoice { model: Some("Gone".into()), ..picked.clone() }, "model"),
    (StartChoice { effort: Some("Gone".into()), ..picked.clone() }, "reasoning"),
    (StartChoice { mode: Some("Gone".into()), ..picked.clone() }, "permission mode"),
    (StartChoice { mode: Some("Full".into()), ..picked.clone() }, "allow this"),
  ] {
    let why = ask(cx, start(Some(choice))).expect_err("a refusal");
    assert!(why.contains(word), "{why}");
  }
  assert!(ask(cx, Method::Overview).unwrap()["threads"].as_array().unwrap().is_empty());

  // One with picks of its own and one with what the settings say.
  let first = ask(cx, start(Some(picked))).unwrap()["thread"].as_str().unwrap().to_string();
  wait(cx, "the first assistant", |_| starts(&project).len() == 1);
  let own = starts(&project).remove(0);
  assert!(own[0].ends_with("second"), "{}", own[0]);
  assert_eq!(option(&own, "--model"), Some("sonnet"));
  assert_eq!(option(&own, "--effort"), Some("low"));
  assert_eq!(option(&own, "--permission-mode"), Some("plan"));

  ask(cx, start(None)).unwrap();
  wait(cx, "the second assistant", |_| starts(&project).len() == 2);
  let usual = starts(&project).into_iter().find(|one| *one != own).unwrap();
  assert!(usual[0].ends_with("own-sign-in"), "{}", usual[0]);
  assert_eq!(option(&usual, "--model"), Some("opus"));
  assert_eq!(option(&usual, "--effort"), Some("high"));
  assert_eq!(option(&usual, "--permission-mode"), Some("manual"));

  // The next message stays on the picked account instead of moving to the app's.
  let saved = |id: &str| ws_conversation::load_all(&root.join("conversations")).into_iter().find(|one| one.id == id);
  wait(cx, "the first turn", |_| saved(&first).is_some_and(|one| !one.working));
  ask(cx, Method::Send { thread: first.clone(), text: "Go on".into() }).unwrap();
  wait(cx, "the second message", |_| saved(&first).is_some_and(|one| format!("{:?}", one.items).contains("Go on") && !one.working));
  let kept = saved(&first).unwrap();
  assert_eq!(kept.account.as_deref(), Some("second"));
  assert_eq!((kept.model.as_deref(), kept.effort.as_deref(), kept.mode.as_deref()), (Some("Sonnet"), Some("Low"), Some("Plan")));

  assert_eq!(ws_storage::Preferences::load(&root.join("preferences.json")).agents, defaults_before);

  // The message box of the phone offers what the conversation takes, with what it goes on with.
  let composer = ask(cx, Method::Composer { thread: first.clone() }).unwrap();
  assert_eq!((composer["model"].as_str(), composer["effort"].as_str(), composer["mode"].as_str()), (Some("Sonnet"), Some("Low"), Some("Plan")));
  assert!(composer["windows"].is_array());

  // A pick of the phone stays with the conversation, and one that is not offered or needs the computer changes nothing.
  let choose =
    |mode: &str| Method::Choose { thread: first.clone(), model: Some("Opus".into()), effort: Some("High".into()), mode: Some(mode.into()) };
  for refused in ["Gone", "Full"] {
    ask(cx, choose(refused)).expect_err("a refusal");
  }
  ask(cx, choose("Ask")).unwrap();
  wait(cx, "the pick", |_| saved(&first).is_some_and(|one| one.mode.as_deref() == Some("Ask")));
  let changed = saved(&first).unwrap();
  assert_eq!((changed.model.as_deref(), changed.effort.as_deref()), (Some("Opus"), Some("High")));
  assert_eq!(ws_storage::Preferences::load(&root.join("preferences.json")).agents, defaults_before);
}
