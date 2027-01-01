//! A paired phone works on the terminals of a real window with real shells: nothing without the switch, one terminal per
//! request, typing and interrupting, panes, a project's task and closing.

use gpui_kit::{AppContext, TestAppContext};
use serde_json::{json, Value};
use std::{
  fs,
  time::{Duration, Instant},
};
use ws_remote::{Identity, Method, ShellKind, Typed};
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

/// The text of a terminal as the phone is sent it, one line per row.
fn text(cx: &mut TestAppContext, project: &str, terminal: &str) -> String {
  let method = Method::Console { project: project.into(), terminal: terminal.into(), history: 200, columns: None, lines: None };
  let console = ask(cx, method).unwrap();
  let row = |row: &Value| row.as_array().unwrap().iter().map(|run| run[0].as_str().unwrap()).collect::<String>();
  console["rows"].as_array().unwrap().iter().map(row).collect::<Vec<_>>().join("\n")
}

/// Waits until a terminal shows `wanted`.
fn wait_for(cx: &mut TestAppContext, project: &str, terminal: &str, wanted: &str) {
  let deadline = Instant::now() + Duration::from_secs(20);
  loop {
    let shown = text(cx, project, terminal);
    if shown.contains(wanted) {
      return;
    }
    assert!(Instant::now() < deadline, "no {wanted:?} in {shown:?}");
    std::thread::sleep(Duration::from_millis(50));
  }
}

/// Types a line and presses Return.
fn run(cx: &mut TestAppContext, project: &str, terminal: &str, line: &str) {
  let typed = Typed { text: Some(line.into()), key: Some("enter".into()), ..Typed::default() };
  ask(cx, Method::ShellInput { project: project.into(), terminal: terminal.into(), typed }).unwrap();
}

#[gpui_kit::test]
fn a_phone_runs_and_returns_to_terminals(cx: &mut TestAppContext) {
  let _turn = crate::turn();
  let dir = tempfile::tempdir().expect("create a data directory");
  let root = dir.path().canonicalize().unwrap();
  std::env::set_var(ws_product::env_name("DATA_DIR"), &root);
  std::env::set_var("SHELL", "/bin/sh");
  let folder = root.join("work");
  fs::create_dir(&folder).unwrap();
  fs::write(folder.join("Makefile"), "greet:\n\t@echo from-the-task\n").unwrap();
  // A second project with the same task, which the computer does not trust.
  let other = root.join("other");
  fs::create_dir(&other).unwrap();
  fs::copy(folder.join("Makefile"), other.join("Makefile")).unwrap();
  let mut trust = ws_storage::Trust::default();
  trust.trust(&folder);
  trust.save(&root.join("trust.json")).unwrap();
  let projects = json!({ "projects": [{ "path": folder, "listed": true }, { "path": other, "listed": true }], "active": folder });
  fs::write(root.join("projects.json"), projects.to_string()).unwrap();
  ws_storage::Preferences { welcome_shown: true, ..Default::default() }.save(&root.join("preferences.json")).unwrap();
  cx.executor().allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
    ws_ui::enable_remote_access(cx);
  });
  draw(cx);
  let project = folder.to_string_lossy().into_owned();
  let shells = |cx: &mut TestAppContext| ask(cx, Method::Shells { project: project.clone() }).unwrap();
  let open = |cx: &mut TestAppContext, request: &str, what: ShellKind| {
    ask(cx, Method::OpenShell { project: project.clone(), request: request.into(), what })
      .map(|answer| answer["terminal"].as_str().unwrap().to_string())
  };
  let shell = ShellKind::Shell { split: None, down: false };

  // Off until the user switches it on: nothing is opened or listed to be started.
  assert_eq!(shells(cx)["granted"], false);
  assert!(open(cx, "a", shell.clone()).is_err());
  let mut identity = Identity::generate(0).unwrap();
  identity.terminals = true;
  let name = if cfg!(debug_assertions) { "remote-dev.json" } else { "remote.json" };
  identity.save(&root.join(name)).unwrap();
  cx.update(ws_ui::enable_remote_access);
  draw(cx);
  assert_eq!(shells(cx)["granted"], true);

  // A request sent again after a lost answer is the same terminal, and coming back to it starts nothing.
  let before = shells(cx)["terminals"].as_array().unwrap().len();
  let first = open(cx, "b", shell.clone()).unwrap();
  assert_eq!(open(cx, "b", shell).unwrap(), first);
  assert_eq!(shells(cx)["terminals"].as_array().unwrap().len(), before + 1);

  // A long command is interrupted, and the shell goes on.
  run(cx, &project, &first, "echo start-$((40+2)); sleep 60 && echo not-$((1+1))");
  wait_for(cx, &project, &first, "start-42");
  // The shell has to have started the command it is to be interrupted in.
  std::thread::sleep(Duration::from_millis(700));
  let interrupt = Typed { key: Some("c".into()), control: true, ..Typed::default() };
  ask(cx, Method::ShellInput { project: project.clone(), terminal: first.clone(), typed: interrupt }).unwrap();
  run(cx, &project, &first, "echo after-$((2+3))");
  wait_for(cx, &project, &first, "after-5");
  let shown = text(cx, &project, &first);
  assert!(!shown.contains("not-2"), "{shown}");

  // A split is a second pane of the same tab.
  let second = open(cx, "c", ShellKind::Shell { split: Some(first.clone()), down: true }).unwrap();
  let listed = shells(cx);
  let place = |id: &str| {
    let found = listed["terminals"].as_array().unwrap().iter().find(|terminal| terminal["id"] == id).unwrap();
    (found["tab"].as_u64().unwrap(), found["pane"].as_u64().unwrap())
  };
  assert_eq!((place(&second).0, place(&second).1), (place(&first).0, 1));

  // A task runs only in a project the computer trusts.
  let task = listed["tasks"].as_array().unwrap().iter().find(|task| task["name"] == "greet").expect("the task")["id"].as_str().unwrap().to_string();
  let refused =
    Method::OpenShell { project: other.to_string_lossy().into_owned(), request: "d".into(), what: ShellKind::Task { task: task.clone() } };
  assert!(ask(cx, refused).is_err());
  let job = open(cx, "e", ShellKind::Task { task: task.clone() }).unwrap();
  let deadline = Instant::now() + Duration::from_secs(20);
  loop {
    let listed = shells(cx);
    let found = listed["tasks"].as_array().unwrap().iter().find(|listed| listed["id"] == task.as_str()).unwrap();
    if found["state"] == "exited" {
      assert_eq!(found["code"], 0);
      break;
    }
    assert!(Instant::now() < deadline, "the task did not end: {found}");
    std::thread::sleep(Duration::from_millis(50));
  }
  // The task's output stays to be read.
  assert!(text(cx, &project, &job).contains("from-the-task"));

  // Closing ends the terminal.
  ask(cx, Method::CloseShell { project: project.clone(), terminal: second.clone() }).unwrap();
  assert!(!shells(cx)["terminals"].as_array().unwrap().iter().any(|terminal| terminal["id"] == second.as_str()));
  ask(cx, Method::CloseShell { project: project.clone(), terminal: first }).unwrap();
}
