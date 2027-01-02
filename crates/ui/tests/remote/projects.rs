//! A paired phone manages the project list of a real window: it clones a fixture into an approved folder, runs one of its actions
//! once the computer trusts it, and switches projects and comes back with the run and the conversation still there.

use gpui_kit::{AppContext as _, TestAppContext};
use serde_json::{json, Value};
use std::{
  fs,
  path::Path,
  process::Command,
  time::{Duration, Instant},
};
use ws_remote::{DebugAction, Method};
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

/// Asks until the answer is as wanted.
fn wait(cx: &mut TestAppContext, method: Method, wanted: impl Fn(&Value) -> bool) -> Value {
  let deadline = Instant::now() + Duration::from_secs(30);
  loop {
    let answer = ask(cx, method.clone()).unwrap();
    if wanted(&answer) {
      return answer;
    }
    assert!(Instant::now() < deadline, "timed out, last answer: {answer}");
    std::thread::sleep(Duration::from_millis(20));
    draw(cx);
  }
}

/// Runs Git in the fixture, without the settings of whoever runs the test.
fn git(folder: &Path, arguments: &[&str]) {
  let status = Command::new("git")
    .args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"])
    .args(arguments)
    .current_dir(folder)
    .status()
    .unwrap();
  assert!(status.success(), "git {arguments:?}");
}

/// Clone, run, switch and return.
#[gpui_kit::test]
fn a_phone_clones_runs_an_action_and_returns_to_it(cx: &mut TestAppContext) {
  let _turn = crate::turn();
  let dir = tempfile::tempdir().expect("create a data directory");
  let root = dir.path().canonicalize().unwrap();
  std::env::set_var(ws_product::env_name("DATA_DIR"), &root);
  let [first, work, other_work, sources] = ["first", "work", "other-work", "sources"].map(|name| root.join(name));
  let fixture = sources.join("fixture");
  let config = fixture.join(ws_storage::config_folder());
  for folder in [&first, &work, &other_work, &config] {
    fs::create_dir_all(folder).unwrap();
  }
  fs::write(
    config.join("tasks.json"),
    json!({ "tasks": [{ "name": "Greet", "command": "echo hello-from-action" }, { "name": "Wait", "command": "sleep 60" }] }).to_string(),
  )
  .unwrap();
  fs::write(fixture.join("check.test.js"), "const test = require(\"node:test\");\ntest(\"adds\", () => {});\n").unwrap();
  git(&fixture, &["init", "--quiet"]);
  git(&fixture, &["add", "."]);
  git(&fixture, &["commit", "--quiet", "-m", "Add actions"]);
  // The fixture is in a listed project, so the phone may clone from it.
  let listed = [&first, &sources].map(|path| json!({ "path": path, "listed": true }));
  fs::write(root.join("projects.json"), json!({ "projects": listed, "active": first }).to_string()).unwrap();
  ws_storage::Preferences { welcome_shown: true, ..Default::default() }.save(&root.join("preferences.json")).unwrap();
  // What the user trusted on the computer: the clone that goes into `work`, and nothing in `other-work`.
  let mut trust = ws_storage::Trust::default();
  trust.trust(&work.join("fixture"));
  trust.save(&root.join("trust.json")).unwrap();
  // Git, the shell and the clone run outside the test's scheduler.
  cx.executor().allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);

  let clone = |folder: &Path, task: &str| Method::CloneProject {
    destination: folder.to_string_lossy().into_owned(),
    url: fixture.to_string_lossy().into_owned(),
    task: task.into(),
    profile: None,
  };
  assert!(ask(cx, clone(&work, "refused")).is_err(), "a folder the computer did not approve");
  ws_remote::save_approved_folders(&root.join("remote-folders.json"), &[work.clone(), other_work.clone()]).unwrap();
  ask(cx, clone(&work, "one")).unwrap();
  // Sending the request again starts no second clone.
  ask(cx, clone(&work, "one")).unwrap();
  ask(cx, clone(&other_work, "two")).unwrap();
  let done = |answer: &Value| answer["tasks"].as_array().unwrap().iter().all(|task| task["state"] != "running");
  let answer = wait(cx, Method::Projects, done);
  assert_eq!(answer["tasks"].as_array().unwrap().len(), 2);
  assert!(answer["tasks"].as_array().unwrap().iter().all(|task| task["state"] == "done"), "{answer}");
  let [project, untrusted] = [&work, &other_work].map(|folder| folder.join("fixture").to_string_lossy().into_owned());
  let row = |answer: &Value, path: &str| answer["projects"].as_array().unwrap().iter().find(|row| row["path"] == path).cloned().unwrap();
  assert_eq!(row(&answer, &project)["trusted"], true);
  assert_eq!(row(&answer, &untrusted)["trusted"], false);

  let actions = Method::Actions { project: project.clone() };
  let run_in = |project: &str| Method::RunAction { project: project.into(), name: "Greet".into(), command: "echo hello-from-action".into() };
  assert!(ask(cx, run_in(&untrusted)).is_err(), "an untrusted project runs nothing");
  assert!(ask(cx, Method::Actions { project: untrusted.clone() }).unwrap()["actions"][0]["run"].is_null());
  let run = run_in(&project);
  let changed = Method::RunAction { project: project.clone(), name: "Greet".into(), command: "echo something-else".into() };
  assert!(ask(cx, changed).is_err(), "only the command that was shown runs");
  ask(cx, run).unwrap();
  let finished = wait(cx, actions.clone(), |answer| answer["actions"][0]["run"]["state"] == "exited");
  assert_eq!(finished["actions"][0]["run"]["code"], 0);
  assert!(finished["actions"][0]["run"]["output"].as_str().unwrap().contains("hello-from-action"), "{finished}");

  // A running action is stopped from the phone.
  let waiting = Method::RunAction { project: project.clone(), name: "Wait".into(), command: "sleep 60".into() };
  ask(cx, waiting).unwrap();
  assert_eq!(ask(cx, actions.clone()).unwrap()["actions"][1]["run"]["state"], "running");
  ask(cx, Method::StopAction { project: project.clone(), name: "Wait".into() }).unwrap();
  // The terminal is asked to stop and, after a moment, ended.
  cx.executor().advance_clock(Duration::from_secs(3));
  wait(cx, actions.clone(), |answer| answer["actions"][1]["run"]["state"] == "stopped");
  assert!(ask(cx, Method::CancelTask { task: "one".into() }).is_err(), "a finished clone has nothing to stop");
  let other = first.to_string_lossy().into_owned();
  ask(cx, Method::Favorite { project: project.clone(), favorite: true }).unwrap();
  ask(cx, Method::OpenProject { project: other.clone() }).unwrap();
  ask(cx, Method::OpenProject { project: project.clone() }).unwrap();
  let answer = ask(cx, Method::Projects).unwrap();
  assert_eq!(row(&answer, &project)["favorite"], true);
  assert_eq!(answer["recent"][0], project.as_str());
  assert_eq!(ask(cx, actions).unwrap()["actions"][0]["run"]["state"], "exited", "the run is still there on return");

  // A file is found by its name, as a path below the project.
  let found =
    wait(cx, Method::FindFiles { place: ws_remote::Place { project: Some(project.clone()), thread: None }, query: "check".into() }, |_| true);
  assert_eq!(found["files"], json!(["check.test.js"]));
  // The tests the files declare are listed, and one runs only as it was shown.
  let listed = wait(cx, Method::ProjectTests { project: project.clone() }, |_| true);
  assert_eq!(listed["tests"][0]["id"], "check.test.js › adds");
  let test = |line| Method::RunTest { project: project.clone(), file: "check.test.js".into(), name: "adds".into(), line };
  assert!(ask(cx, test(7)).is_err(), "a line that holds no such test");
  ask(cx, test(1)).unwrap();
  wait(cx, Method::ProjectTests { project: project.clone() }, |answer| {
    answer["tests"][0]["run"]["output"].as_str().is_some_and(|output| output.contains("pass 1"))
  });
}

/// The debugger of an untrusted project starts nothing, and breakpoints are set on files of the project only.
#[gpui_kit::test]
fn a_phone_marks_lines_and_cannot_debug_an_untrusted_project(cx: &mut TestAppContext) {
  let _turn = crate::turn();
  let dir = tempfile::tempdir().expect("create a data directory");
  let root = dir.path().canonicalize().unwrap();
  std::env::set_var(ws_product::env_name("DATA_DIR"), &root);
  let project = root.join("project");
  fs::create_dir_all(&project).unwrap();
  fs::write(project.join("test_a.py"), "def test_a():\n  pass\n").unwrap();
  let listed = json!({ "projects": [{ "path": project, "listed": true }], "active": project });
  fs::write(root.join("projects.json"), listed.to_string()).unwrap();
  ws_storage::Preferences { welcome_shown: true, ..Default::default() }.save(&root.join("preferences.json")).unwrap();
  cx.executor().allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);

  let project = project.to_string_lossy().into_owned();
  let debug = |action| Method::Debug { project: project.clone(), action };
  let start = DebugAction::Start { file: "test_a.py".into(), name: "test_a".into() };
  assert!(ask(cx, debug(start)).is_err(), "an untrusted project is not built");
  let marked = ask(cx, debug(DebugAction::Breakpoint { file: "test_a.py".into(), line: 1 })).unwrap();
  assert_eq!(marked["breakpoints"], json!([{ "file": "test_a.py", "line": 1 }]));
  assert_eq!(marked["status"], "idle");
  assert!(ask(cx, debug(DebugAction::Breakpoint { file: "../outside.py".into(), line: 0 })).is_err());
  let cleared = ask(cx, debug(DebugAction::Breakpoint { file: "test_a.py".into(), line: 1 })).unwrap();
  assert_eq!(cleared["breakpoints"], json!([]));
}
