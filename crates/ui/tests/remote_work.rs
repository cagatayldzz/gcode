//! Approving, restoring and discarding a conversation's work as a phone does, against a real window, a stand-in assistant and a
//! temporary repository with a bare `origin`: a changed file or HEAD refuses an old review, an interrupted push is finished
//! without a second commit, and unrelated local edits survive every step. No hosting account is connected, so the pull request
//! itself fails, which has to be told after the push that did happen.

// The stand-in for the service that writes commit messages.
#[path = "common/commit_service.rs"]
mod commit_service;

use gpui_kit::{AppContext, TestAppContext};
use serde_json::{json, Value};
use std::{
  fs,
  path::Path,
  process::Command,
  time::{Duration, Instant},
};
use ws_remote::{Method, WorkAction};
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

/// Runs `git` in a test repository and gives what it printed.
fn git(folder: &Path, arguments: &[&str]) -> String {
  let output = Command::new("git").arg("-C").arg(folder).args(arguments).output().expect("run git");
  assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Asks until `ready` holds for the answer.
fn until(cx: &mut TestAppContext, thread: &str, action: WorkAction, ready: impl Fn(&Value) -> bool) -> Value {
  let deadline = Instant::now() + Duration::from_secs(30);
  loop {
    draw(cx);
    let answer = ask(cx, Method::Work { thread: thread.to_string(), action: action.clone() });
    if let Ok(answer) = &answer {
      if ready(answer) {
        return answer.clone();
      }
    }
    assert!(Instant::now() < deadline, "timed out: {answer:?}");
    std::thread::sleep(Duration::from_millis(20));
  }
}

/// One request about the conversation's work.
fn work(cx: &mut TestAppContext, thread: &str, action: WorkAction) -> Result<Value, String> {
  ask(cx, Method::Work { thread: thread.to_string(), action })
}

/// The review with a branch name for the conversation that has none.
fn review() -> WorkAction {
  WorkAction::Review { branch: Some("work-1".into()), file: Some("notes.txt".into()) }
}

/// The approval of the review `revision` with these files.
fn approve(revision: &Value, files: &[&str]) -> WorkAction {
  WorkAction::Approve {
    revision: revision.as_str().expect("a revision").to_string(),
    branch: Some("work-1".into()),
    files: files.iter().map(|file| file.to_string()).collect(),
  }
}

/// The whole way of one conversation's work.
#[gpui_kit::test]
fn a_phone_approves_restores_and_discards_reviewed_work(cx: &mut TestAppContext) {
  let dir = tempfile::tempdir().expect("create a data directory");
  let root = dir.path().canonicalize().unwrap();
  std::env::set_var(ws_product::env_name("DATA_DIR"), &root);
  // An approval commits, so a message is needed, which must not come from whatever the machine has set up.
  commit_service::use_stand_in();
  let project = root.join("project");
  let origin = root.join("origin.git");
  fs::create_dir(&project).unwrap();
  git(&root, &["init", "--bare", "-b", "main", "origin.git"]);
  git(&project, &["init", "-b", "main"]);
  git(&project, &["config", "user.name", "Tester"]);
  git(&project, &["config", "user.email", "tester@example.com"]);
  fs::write(project.join("notes.txt"), "before\n").unwrap();
  fs::write(project.join("other.txt"), "kept\n").unwrap();
  git(&project, &["add", "."]);
  git(&project, &["commit", "-m", "Start"]);
  git(&project, &["remote", "add", "origin", &origin.to_string_lossy()]);
  git(&project, &["push", "origin", "main"]);
  // An edit of the user's own, which nothing here may touch.
  fs::write(project.join("other.txt"), "kept\nlocal\n").unwrap();
  let unrelated = || fs::read_to_string(project.join("other.txt")).unwrap();

  fs::write(root.join("projects.json"), json!({ "projects": [{ "path": project, "listed": true }], "active": project }).to_string()).unwrap();
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_turns.sh");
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
  });
  draw(cx);

  let path = project.to_string_lossy().into_owned();
  let started = ask(cx, Method::Start { project: path, text: "change".into(), choice: None }).expect("a new conversation");
  let thread = started["thread"].as_str().unwrap().to_string();
  let unnamed = WorkAction::Review { branch: None, file: None };
  let seen = until(cx, &thread, unnamed, |seen| seen["files"][0]["path"] == "notes.txt" && seen["blocked"].is_null());
  assert_eq!(seen["needs_branch"], true);
  assert_eq!(seen["revision"], Value::Null, "nothing can be approved without a branch name");

  let first = work(cx, &thread, review()).unwrap();
  assert_eq!(first["step"], "publish");
  assert!(first["patch"]["text"].as_str().unwrap().contains("+after"), "{first}");
  assert_eq!((&first["files"][0]["added"], &first["files"][0]["removed"]), (&json!(1), &json!(1)));

  // Restoring: a file edited after the preview is refused, and the next preview restores only the turn's file.
  let at = first["points"][0]["at"].as_u64().expect("a restore point") as usize;
  let preview = WorkAction::RestorePreview { at };
  let shown = work(cx, &thread, preview.clone()).unwrap();
  assert_eq!(shown["files"][0]["path"], "notes.txt");
  fs::write(project.join("notes.txt"), "after\nedited\n").unwrap();
  let old = shown["revision"].as_str().unwrap().to_string();
  let refused = work(cx, &thread, WorkAction::Restore { at, revision: old }).unwrap();
  assert_eq!(refused["ok"], false, "{refused}");
  assert_eq!(fs::read_to_string(project.join("notes.txt")).unwrap(), "after\nedited\n");
  let shown = work(cx, &thread, preview).unwrap();
  let revision = shown["revision"].as_str().unwrap().to_string();
  let restored = work(cx, &thread, WorkAction::Restore { at, revision }).unwrap();
  assert_eq!(restored["ok"], true, "{restored}");
  assert_eq!(fs::read_to_string(project.join("notes.txt")).unwrap(), "before\n");
  assert_eq!(unrelated(), "kept\nlocal\n");
  assert!(work(cx, &thread, WorkAction::Recover { recovery: "refs/heads/main".into() }).is_err(), "only this conversation's points");
  let recovery = restored["recovery"].as_str().unwrap().to_string();
  assert_eq!(work(cx, &thread, WorkAction::Recover { recovery }).unwrap()["ok"], true);
  assert_eq!(fs::read_to_string(project.join("notes.txt")).unwrap(), "after\nedited\n");

  // A review is named after what it showed, so a name that fits nothing on offer commits nothing.
  let other = Value::from("0".repeat(40));
  work(cx, &thread, approve(&other, &["notes.txt"])).unwrap();
  let refused = until(cx, &thread, review(), |seen| seen["busy"] == false && !seen["problem"].is_null());
  assert!(refused["problem"].as_str().unwrap().contains("changed since"), "{refused}");
  assert!(!ws_git::has_branch(&project, "work-1"));

  // A HEAD that moved refuses the review too.
  git(&project, &["commit", "--allow-empty", "-m", "Meanwhile"]);
  work(cx, &thread, approve(&refused["revision"], &["notes.txt"])).unwrap();
  until(cx, &thread, review(), |seen| seen["busy"] == false && !seen["problem"].is_null());
  assert!(!ws_git::has_branch(&project, "work-1"));

  // The push is interrupted: the commit stays, and the next approval only pushes.
  let away = root.join("away.git");
  fs::rename(&origin, &away).unwrap();
  let seen = work(cx, &thread, review()).unwrap();
  work(cx, &thread, approve(&seen["revision"], &["notes.txt"])).unwrap();
  let stopped = until(cx, &thread, review(), |seen| seen["busy"] == false && !seen["problem"].is_null() && seen["commits"] == 1);
  assert_eq!((&stopped["step"], &stopped["pushed"], &stopped["files"]), (&json!("publish"), &json!(false), &json!([])));
  let committed = git(&project, &["rev-parse", "work-1"]);
  fs::rename(&away, &origin).unwrap();
  work(cx, &thread, approve(&stopped["revision"], &[])).unwrap();
  let pushed = until(cx, &thread, review(), |seen| seen["busy"] == false && seen["pushed"] == true && !seen["problem"].is_null());
  assert_eq!(pushed["step"], "open_pull_request", "{pushed}");
  assert_eq!(pushed["pull_request"], Value::Null);
  assert_eq!(git(&project, &["rev-parse", "work-1"]), committed, "no second commit");
  assert_eq!(git(&origin, &["rev-parse", "work-1"]), committed);
  // The line added by hand above is no part of the turn, so it stays out of the commit.
  assert_eq!(git(&project, &["show", "work-1:notes.txt"]).trim(), "after");
  assert_eq!(unrelated(), "kept\nlocal\n");

  // Discarding names what was shown; a later change to what it would do refuses it. The file holds a line the turn did not
  // write, so it is left as it is.
  let plan = work(cx, &thread, WorkAction::DiscardPreview).unwrap();
  assert_eq!(plan["deleted_branch"], "work-1", "{plan}");
  assert_eq!(plan["pushed"], "work-1");
  assert_eq!(plan["kept"], json!(["notes.txt"]), "{plan}");
  let discard = |plan: &Value| WorkAction::Discard {
    revision: plan["revision"].as_str().unwrap().to_string(),
    delete_branch: Some("work-1".into()),
    close_request: None,
  };
  // Back to what the turn left, so discarding would now take it back as well.
  fs::write(project.join("notes.txt"), "after\n").unwrap();
  work(cx, &thread, discard(&plan)).unwrap();
  until(cx, &thread, review(), |seen| seen["busy"] == false && !seen["problem"].is_null());
  assert!(ws_git::has_branch(&project, "work-1"));
  assert_eq!(git(&origin, &["rev-parse", "work-1"]), committed);

  let plan = work(cx, &thread, WorkAction::DiscardPreview).unwrap();
  work(cx, &thread, discard(&plan)).unwrap();
  let deadline = Instant::now() + Duration::from_secs(30);
  while ws_git::has_branch(&project, "work-1") || !git(&origin, &["branch", "--list", "work-1"]).is_empty() {
    draw(cx);
    assert!(Instant::now() < deadline, "timed out discarding");
    std::thread::sleep(Duration::from_millis(20));
  }
  assert_eq!(fs::read_to_string(project.join("notes.txt")).unwrap(), "before\n");
  assert_eq!(unrelated(), "kept\nlocal\n");
}
