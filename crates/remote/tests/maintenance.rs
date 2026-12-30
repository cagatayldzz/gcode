//! Maintenance and recovery from a phone, on temporary repositories: restoring a stash, a patch taken out and put back,
//! tags, a recovery that is looked at and not carried out, a bisect the desktop finishes, and refusals of what moved.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use std::{
  fs,
  path::{Path, PathBuf},
  process::Command,
};
use tempfile::TempDir;
use ws_remote::{append_upload, begin_upload, maintenance, maintenance_task, repository, Maintenance, Method, RepositoryAction};

/// The requests and answers the mobile app's tests read too.
const FIXTURE: &str = include_str!("fixtures/maintenance.json");

/// Runs `git` in a fixture and returns what it printed.
fn git(root: &Path, arguments: &[&str]) -> String {
  let output = Command::new("git").arg("-C").arg(root).args(arguments).output().unwrap();
  assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Writes a file and commits everything.
fn commit(root: &Path, file: &str, text: &str, message: &str) -> String {
  fs::write(root.join(file), text).unwrap();
  git(root, &["add", "-A"]);
  git(root, &["commit", "-qm", message]);
  git(root, &["rev-parse", "HEAD"])
}

/// A repository with one commit of `a.txt`.
fn fixture() -> (TempDir, PathBuf) {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  git(&root, &["init", "-qb", "main"]);
  for (key, value) in [("user.name", "Test"), ("user.email", "test@example.invalid"), ("commit.gpgsign", "false"), ("core.autocrlf", "false")] {
    git(&root, &["config", key, value]);
  }
  commit(&root, "a.txt", "one\n", "one");
  (folder, root)
}

/// Sends a request as the phone writes it.
fn ask_with(root: &Path, uploads: &Path, request: Value) -> Result<Value, String> {
  maintenance(root, &serde_json::from_value::<Maintenance>(request).unwrap(), uploads)
}

/// A request that needs no uploads.
fn ask(root: &Path, request: Value) -> Result<Value, String> {
  ask_with(root, Path::new("/nowhere"), request)
}

/// The answer to a request that has to work.
fn done(root: &Path, request: Value) -> Value {
  ask(root, request).unwrap()
}

/// Whether an answer has the fields the fixture promises the phone.
fn same_shape(name: &str, answer: &Value) {
  let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
  let keys = |value: &Value| value.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
  assert_eq!(keys(answer), keys(&fixture[name]), "{name}");
}

/// Every request the phone writes is read, both as a method and by its tool.
#[test]
fn reads_what_the_phone_writes() {
  let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
  for request in fixture["requests"].as_array().unwrap() {
    let method: Method = serde_json::from_value(request.clone()).unwrap();
    assert!(matches!(method, Method::Repository { action: RepositoryAction::Maintenance { .. }, .. }), "{request}");
  }
}

/// A stash is restored to the working tree and stays in the list; an old screen cannot restore or drop it blindly.
#[test]
fn restores_a_stash_and_keeps_it() {
  let (_folder, root) = fixture();
  fs::write(root.join("a.txt"), "changed\n").unwrap();
  git(&root, &["stash", "push", "-m", "work"]);
  let list = done(&root, json!({ "tool": "stashes" }));
  same_shape("stashes", &list);
  let id = list["entries"][0]["id"].clone();
  assert!(done(&root, json!({ "tool": "stash", "stash": id }))["patch"].as_str().unwrap().contains("+changed"));

  // Something is written after the list was shown.
  fs::write(root.join("new.txt"), "new\n").unwrap();
  let refused = ask(&root, json!({ "tool": "apply_stash", "stash": id, "state": list["state"] }));
  assert!(refused.unwrap_err().contains("changed since"));
  assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "one\n");

  let state = done(&root, json!({ "tool": "stashes" }))["state"].clone();
  let after = done(&root, json!({ "tool": "apply_stash", "stash": id, "state": state }));
  assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "changed\n");
  assert_eq!(after["entries"].as_array().unwrap().len(), 1);

  let dropped = done(&root, json!({ "tool": "drop_stash", "stash": id }));
  assert!(dropped["entries"].as_array().unwrap().is_empty());
  assert!(ask(&root, json!({ "tool": "drop_stash", "stash": id })).is_err());
}

/// A patch taken out on the phone applies again after the changes are gone, and only as previewed.
#[test]
fn takes_a_patch_out_and_puts_it_back() {
  let (_folder, root) = fixture();
  fs::write(root.join("a.txt"), "one\ntwo\n").unwrap();
  let exported = done(&root, json!({ "tool": "export_patch" }));
  same_shape("export_patch", &exported);
  let patch = STANDARD.decode(exported["data"].as_str().unwrap()).unwrap();
  git(&root, &["checkout", "--", "a.txt"]);
  // One commit is named by the short id a person types.
  let short = git(&root, &["rev-parse", "--short", "HEAD"]);
  assert_eq!(done(&root, json!({ "tool": "export_patch", "commit": short }))["files"][0]["path"], "a.txt");

  let uploads = tempfile::tempdir().unwrap();
  let upload = || {
    begin_upload(uploads.path(), "p1", "changes.patch", patch.len() as u64).unwrap();
    append_upload(uploads.path(), "p1", 0, &STANDARD.encode(&patch)).unwrap();
  };
  upload();
  let preview = ask_with(&root, uploads.path(), json!({ "tool": "preview_patch", "upload": "p1" })).unwrap();
  same_shape("preview_patch", &preview);
  assert_eq!(preview["problem"], Value::Null);
  assert_eq!(preview["files"][0]["path"], "a.txt");
  let apply = |revision: &Value, state: &Value| {
    ask_with(&root, uploads.path(), json!({ "tool": "apply_patch", "upload": "p1", "revision": revision, "state": state }))
  };

  assert!(apply(&json!("another"), &preview["state"]).unwrap_err().contains("patch changed"));
  fs::write(root.join("b.txt"), "b\n").unwrap();
  assert!(apply(&preview["revision"], &preview["state"]).unwrap_err().contains("changed since"));
  assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "one\n");

  let preview = ask_with(&root, uploads.path(), json!({ "tool": "preview_patch", "upload": "p1" })).unwrap();
  apply(&preview["revision"], &preview["state"]).unwrap();
  assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "one\ntwo\n");
  // The upload is used up.
  assert!(apply(&preview["revision"], &preview["state"]).is_err());
}

/// Tags are made and removed; one that was moved since it was shown stays.
#[test]
fn keeps_a_tag_that_moved() {
  let (_folder, root) = fixture();
  let first = git(&root, &["rev-parse", "HEAD"]);
  let made = done(&root, json!({ "tool": "create_tag", "name": "v1", "commit": first, "message": "First" }));
  same_shape("tags", &made);
  let shown = made["tags"][0]["id"].clone();
  commit(&root, "a.txt", "two\n", "two");
  git(&root, &["tag", "-f", "v1"]);
  assert!(ask(&root, json!({ "tool": "delete_tag", "name": "v1", "object": shown })).unwrap_err().contains("changed"));
  let now = done(&root, json!({ "tool": "tags" }))["tags"][0]["id"].clone();
  assert!(done(&root, json!({ "tool": "delete_tag", "name": "v1", "object": now }))["tags"].as_array().unwrap().is_empty());
}

/// Looking at a recovery changes nothing, so canceling it leaves the repository as it was; carrying it out only adds a branch,
/// and not once HEAD moved.
#[test]
fn cancels_a_recovery_without_changing_anything() {
  let (_folder, root) = fixture();
  let lost = commit(&root, "a.txt", "two\n", "two");
  git(&root, &["reset", "-q", "--hard", "HEAD~1"]);
  let refs = || git(&root, &["show-ref"]) + &git(&root, &["rev-parse", "HEAD"]) + &git(&root, &["status", "--porcelain"]);
  let before = refs();

  let log = done(&root, json!({ "tool": "reflog" }));
  same_shape("reflog", &log);
  let preview = done(&root, json!({ "tool": "recovery", "commit": lost }));
  same_shape("recovery", &preview);
  assert_eq!(preview["commits"][0]["summary"], "two");
  assert_eq!(refs(), before);

  commit(&root, "c.txt", "c\n", "three");
  let stale = ask(&root, json!({ "tool": "recover", "commit": lost, "name": "rescue", "head": preview["head"] }));
  assert!(stale.unwrap_err().contains("changed since"));
  assert!(!git(&root, &["branch", "--list", "rescue"]).contains("rescue"));

  let head = git(&root, &["rev-parse", "HEAD"]);
  done(&root, json!({ "tool": "recover", "commit": lost, "name": "rescue", "head": head }));
  assert_eq!(git(&root, &["rev-parse", "rescue"]), lost);
  assert_eq!(git(&root, &["symbolic-ref", "--short", "HEAD"]), "main");
}

/// A bisect started and marked on the phone is left there, and finished with the desktop's own operations.
#[test]
fn leaves_a_bisect_for_the_desktop_to_finish() {
  let (_folder, root) = fixture();
  let good = git(&root, &["rev-parse", "HEAD"]);
  for number in 2..=8 {
    commit(&root, "a.txt", &format!("{number}\n"), &format!("commit {number}"));
  }
  // The problem came with the sixth commit.
  let bad = |root: &Path| fs::read_to_string(root.join("a.txt")).unwrap().trim().parse::<u32>().is_ok_and(|number| number >= 6);

  let idle = done(&root, json!({ "tool": "bisect" }));
  assert_eq!(idle["running"], false);
  let started = done(&root, json!({ "tool": "bisect_start", "bad": "HEAD", "good": good, "state": idle["state"] }));
  same_shape("bisect", &started);
  let mark = if bad(&root) { "bad" } else { "good" };
  done(&root, json!({ "tool": "bisect_mark", "mark": mark, "state": started["state"] }));
  // The same verdict from the old screen is not recorded twice.
  let again = ask(&root, json!({ "tool": "bisect_mark", "mark": mark, "state": started["state"] }));
  assert!(again.unwrap_err().contains("changed since"));

  // The phone goes away here; the desktop reads the same search and goes on.
  assert!(ws_git::bisect_state(&root).unwrap().is_some());
  for _ in 0..5 {
    let mark = if bad(&root) { ws_git::Mark::Bad } else { ws_git::Mark::Good };
    ws_git::bisect_mark(&root, mark).unwrap();
    // Asked of the log, since the words Git prints differ between its versions.
    if ws_git::bisect_found(&root).is_some() {
      break;
    }
  }
  assert!(ws_git::bisect_found(&root).is_some());

  // A phone that comes back is told what was found and can end it.
  let found = done(&root, json!({ "tool": "bisect" }));
  assert_eq!(found["found"], true);
  assert!(found["message"].as_str().unwrap().contains("commit 6"));
  let ended = done(&root, json!({ "tool": "bisect_reset", "state": found["state"] }));
  assert_eq!(ended["running"], false);
  assert_eq!(git(&root, &["symbolic-ref", "--short", "HEAD"]), "main");
}

/// Status says what is there and why something cannot be done; an untrusted project's submodules are not updated, and what
/// moved since the status was shown is refused.
#[test]
fn reports_status_and_health() {
  let (_folder, root) = fixture();
  fs::write(root.join(".git/hooks/pre-commit"), "#!/bin/sh\n").unwrap();
  git(&root, &["config", "commit.gpgsign", "true"]);
  let status = done(&root, json!({ "tool": "status" }));
  same_shape("status", &status);
  assert_eq!(status["trusted"], false);
  assert_eq!(status["signing"]["enabled"], true);
  assert_eq!(status["hooks"][0]["name"], "pre-commit");
  assert_eq!(status["hooks"][0]["runs"], false);
  assert!(status["submodules_unavailable"].is_string());

  let task = |state: &Value| {
    let request: Maintenance = serde_json::from_value(json!({ "tool": "update_submodules", "task": "t", "state": state })).unwrap();
    maintenance_task(&root, &request)
  };
  let untrusted = task(&status["state"]);
  assert_eq!(untrusted["ok"], false);
  assert!(untrusted["message"].as_str().unwrap().contains("Trust"));
  assert!(task(&json!("old"))["message"].as_str().unwrap().contains("changed since"));

  let health = done(&root, json!({ "tool": "health" }));
  same_shape("health", &health);
  // The method that answers the rest of `repository` leaves maintenance to the application.
  let request = serde_json::from_value(json!({ "action": "maintenance", "tool": "health" })).unwrap();
  assert!(repository(&root, &request, &[]).is_err());
}
