//! What a phone stages, commits and publishes, against temporary repositories, and the tasks that carry out what takes long.
//! The answers have the fields of `fixtures/git.json`, which the mobile app's tests read.

use serde_json::{json, Value};
use std::{collections::BTreeSet, fs, path::Path, process::Command, sync::mpsc, time::Duration};
use tempfile::TempDir;
use ws_remote::{git_action, git_diff, git_message, git_stage, git_status, GitAction, GitSide, GitTasks};

/// The answers both apps are tested against.
const FIXTURES: &str = include_str!("fixtures/git.json");

/// Runs `git` in a test repository and returns what it printed.
fn git(root: &Path, arguments: &[&str]) -> String {
  let output = Command::new("git").arg("-C").arg(root).args(arguments).output().unwrap();
  assert!(output.status.success(), "{arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Twenty numbered lines with these ones replaced.
fn lines(changed: &[usize]) -> String {
  (1..=20).map(|line| if changed.contains(&line) { format!("changed {line}\n") } else { format!("line {line}\n") }).collect()
}

/// A repository with a folder `app`, one pushed commit and the bare remote it pushed to.
fn repository() -> (TempDir, std::path::PathBuf) {
  let folder = tempfile::tempdir().unwrap();
  git(folder.path(), &["init", "--quiet", "--bare", "-b", "main", "remote.git"]);
  git(folder.path(), &["clone", "--quiet", "remote.git", "work"]);
  let work = folder.path().join("work");
  for (key, value) in [("user.name", "Tester"), ("user.email", "tester@example.com"), ("commit.gpgsign", "false")] {
    git(&work, &["config", key, value]);
  }
  git(&work, &["symbolic-ref", "HEAD", "refs/heads/main"]);
  fs::create_dir(work.join("app")).unwrap();
  fs::write(work.join("app/file.txt"), lines(&[])).unwrap();
  fs::write(work.join("outside.txt"), "one\n").unwrap();
  git(&work, &["add", "--all"]);
  git(&work, &["commit", "--quiet", "-m", "Start"]);
  git(&work, &["push", "--quiet", "--set-upstream", "origin", "main"]);
  (folder, work)
}

/// The names of the fields of an object.
fn fields(value: &Value) -> BTreeSet<&str> {
  value.as_object().unwrap().keys().map(String::as_str).collect()
}

/// The text of a field.
fn text(value: &Value, field: &str) -> String {
  value[field].as_str().unwrap().to_string()
}

/// From one of two hunks to the test remote, with the answers the phone reads.
#[test]
fn stages_commits_and_pushes_what_was_reviewed() {
  let (folder, work) = repository();
  let app = work.join("app");
  fs::write(app.join("file.txt"), lines(&[2, 18])).unwrap();
  let fixtures: Value = serde_json::from_str(FIXTURES).unwrap();

  let diff = git_diff(&app, "file.txt", GitSide::Unstaged).unwrap();
  assert_eq!(fields(&diff), fields(&fixtures["diff"]));
  assert_eq!(diff["hunks"].as_array().unwrap().len(), 2);
  let staged = git_stage(&app, "file.txt", GitSide::Unstaged, &text(&diff, "revision"), &[0]).unwrap();
  assert_eq!(staged["ok"], true, "{staged}");
  // The selection made on the old diff has to be looked at again.
  let again = git_stage(&app, "file.txt", GitSide::Unstaged, &text(&diff, "revision"), &[0]).unwrap();
  assert_eq!(again["code"], "stale");

  let status = git_status(&app, None).unwrap();
  assert_eq!(fields(&status), fields(&fixtures["status"]));
  assert_eq!(status["staged"], json!([{ "path": "file.txt", "kind": "M" }]));
  assert_eq!(status["unstaged"], status["staged"]);
  let commit = GitAction::Commit {
    summary: "Change the start".into(),
    description: String::new(),
    branch: text(&status, "branch"),
    head: text(&status, "head"),
    index: text(&status, "index"),
  };
  let done = git_action(&app, &commit, None);
  assert_eq!(done["ok"], true, "{done}");
  // Sending it again commits nothing more: HEAD is not the reviewed one.
  assert_eq!(git_action(&app, &commit, None)["code"], "stale");

  let status = git_status(&app, None).unwrap();
  assert_eq!(fields(&status["push"]), fields(&fixtures["status"]["push"]));
  assert_eq!(status["push"]["ahead"], 1);
  let push = GitAction::Push { branch: "main".into(), head: text(&status, "head"), remote: "origin".into(), remote_branch: "main".into() };
  let done = git_action(&app, &push, None);
  assert_eq!(done["ok"], true, "{done}");
  assert_eq!(git(&folder.path().join("remote.git"), &["show", "main:app/file.txt"]), lines(&[2]));
  assert_eq!(fs::read_to_string(app.join("file.txt")).unwrap(), lines(&[2, 18]));
  assert!(git_diff(&app, "file.txt", GitSide::Unstaged).unwrap()["hunks"][0]["text"].as_str().unwrap().contains("+changed 18"));
}

/// Only the folder the phone was given is listed and changed; what is staged elsewhere keeps it from committing.
#[test]
fn stays_inside_the_folder() {
  let (_folder, work) = repository();
  let app = work.join("app");
  fs::write(work.join("outside.txt"), "two\n").unwrap();
  fs::write(app.join("file.txt"), lines(&[1])).unwrap();
  let status = git_status(&app, None).unwrap();
  assert_eq!(status["unstaged"], json!([{ "path": "file.txt", "kind": "M" }]));
  for path in ["../outside.txt", "/etc/hosts", ".git/config", ".GIT/config", ""] {
    assert!(git_diff(&app, path, GitSide::Unstaged).is_err(), "{path}");
    assert!(git_stage(&app, path, GitSide::Unstaged, "", &[]).is_err(), "{path}");
  }
  git(&work, &["add", "--all"]);
  let status = git_status(&app, None).unwrap();
  assert_eq!(status["outside"], 1);
  let commit = GitAction::Commit {
    summary: "Both".into(),
    description: String::new(),
    branch: "main".into(),
    head: text(&status, "head"),
    index: text(&status, "index"),
  };
  assert_eq!(git_action(&app, &commit, None)["ok"], false);
  assert_eq!(git_status(&app, None).unwrap()["head"], status["head"]);
}

/// A message is written for the reviewed changes only, and a diff with what looks like a credential waits for the user.
#[test]
fn writes_messages_after_review() {
  let (_folder, work) = repository();
  let secret = format!("token = \"ghp_{}\"\n", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8");
  fs::write(work.join("app/key.txt"), secret).unwrap();
  git(&work, &["add", "--all"]);
  let index = text(&git_status(&work, None).unwrap(), "index");
  let written = |patch: &str| Ok((format!("{} lines", patch.lines().count().min(1)), String::new(), false));
  let held = git_message(&work, &index, false, written);
  assert_eq!(held["state"], "review", "{held}");
  assert_eq!(held["findings"][0]["file"], "app/key.txt");
  assert!(!held.to_string().contains("ghp_"));
  let done = git_message(&work, &index, true, written);
  assert_eq!((done["ok"].as_bool(), done["summary"].as_str()), (Some(true), Some("1 lines")));
  assert_eq!(git_message(&work, "another", true, written)["code"], "stale");
}

/// A task runs once however often it is asked for, one repository has one at a time, and an unknown one is said to be.
#[test]
fn runs_each_task_once() {
  let (_folder, work) = repository();
  let tasks = GitTasks::default();
  let (release, held) = mpsc::channel::<()>();
  let wait = Duration::from_millis(10);
  let started = tasks.run("one", &work, "push".into(), move || held.recv().map_or(json!({}), |()| json!({ "state": "done", "ok": true })), wait);
  assert_eq!(started.unwrap()["state"], "running");
  assert_eq!(tasks.run("one", &work, "push".into(), || panic!("started twice"), wait).unwrap()["state"], "running");
  assert!(tasks.run("one", &work, "fetch".into(), || json!({}), wait).is_err());
  assert_eq!(tasks.run("two", &work.join("app"), "fetch".into(), || json!({}), wait).unwrap()["code"], "busy");
  release.send(()).unwrap();
  assert_eq!(tasks.state("one", Duration::from_secs(10))["ok"], true);
  assert_eq!(tasks.state("two", wait)["state"], "unknown");
}
