//! What a paired phone stages, commits and pushes, against a real window: the folder comes from what the computer lists, the
//! push goes to a remote on disk, and a folder of the phone's own naming is refused.

use gpui_kit::{AppContext, TestAppContext};
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};
use ws_remote::{GitAction, GitSide, Method, Place};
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

/// Runs `git` in a test repository and returns what it printed.
fn git(root: &Path, arguments: &[&str]) -> String {
  let output = Command::new("git").arg("-C").arg(root).args(arguments).output().unwrap();
  assert!(output.status.success(), "{arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8_lossy(&output.stdout).into_owned()
}

/// A change is reviewed, staged, committed and pushed to a test remote through the window's own dispatch.
#[gpui_kit::test]
fn a_phone_commits_and_pushes(cx: &mut TestAppContext) {
  let _turn = crate::turn();
  let dir = tempfile::tempdir().expect("create a data directory");
  let root = dir.path();
  std::env::set_var(ws_product::env_name("DATA_DIR"), root);
  git(root, &["init", "--quiet", "--bare", "-b", "main", "remote.git"]);
  git(root, &["clone", "--quiet", "remote.git", "project"]);
  let project = root.join("project");
  for (key, value) in [("user.name", "Tester"), ("user.email", "tester@example.com"), ("commit.gpgsign", "false")] {
    git(&project, &["config", key, value]);
  }
  git(&project, &["symbolic-ref", "HEAD", "refs/heads/main"]);
  fs::write(project.join("a.txt"), "one\n").unwrap();
  fs::write(root.join("projects.json"), json!({ "projects": [{ "path": project, "listed": true }], "active": project }).to_string()).unwrap();
  ws_storage::Preferences { welcome_shown: true, ..Default::default() }.save(&root.join("preferences.json")).unwrap();
  cx.executor().allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);
  let place = Place { project: Some(project.to_string_lossy().into_owned()), thread: None };

  let elsewhere = Place { project: Some(root.to_string_lossy().into_owned()), thread: None };
  assert!(ask(cx, Method::GitStatus { place: elsewhere, remote: None }).is_err());

  let side = GitSide::Unstaged;
  let diff = ask(cx, Method::GitDiff { place: place.clone(), path: "a.txt".into(), side }).unwrap();
  let revision = diff["revision"].as_str().unwrap().to_string();
  let staged = ask(cx, Method::GitStage { place: place.clone(), path: "a.txt".into(), side, revision, hunks: Vec::new() }).unwrap();
  assert_eq!(staged["ok"], true, "{staged}");
  let status = ask(cx, Method::GitStatus { place: place.clone(), remote: None }).unwrap();
  let text = |value: &Value, field: &str| value[field].as_str().unwrap().to_string();
  let commit = GitAction::Commit {
    summary: "Add a file".into(),
    description: String::new(),
    branch: text(&status, "branch"),
    head: text(&status, "head"),
    index: text(&status, "index"),
  };
  let done = ask(cx, Method::GitRun { place: place.clone(), task: "one".into(), action: commit }).unwrap();
  assert_eq!(done["ok"], true, "{done}");

  let status = ask(cx, Method::GitStatus { place: place.clone(), remote: None }).unwrap();
  let push = GitAction::Push { branch: "main".into(), head: text(&status, "head"), remote: "origin".into(), remote_branch: "main".into() };
  let done = ask(cx, Method::GitRun { place, task: "two".into(), action: push }).unwrap();
  assert_eq!(done["ok"], true, "{done}");
  assert_eq!(ask(cx, Method::GitTask { task: "two".into() }).unwrap(), done);
  assert_eq!(git(&root.join("remote.git"), &["show", "main:a.txt"]), "one\n");
}
