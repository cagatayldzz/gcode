//! What a phone does with a repository, on temporary ones: the graph, branches, merges and rebases that stop on conflicts,
//! resolving them, and aborting with everything as it was.

use serde_json::{json, Value};
use std::{
  fs,
  path::{Path, PathBuf},
  process::Command,
};
use tempfile::TempDir;
use ws_remote::{repository, RepositoryAction};

/// Runs `git` in a fixture and returns what it printed.
fn git(root: &Path, arguments: &[&str]) -> String {
  let output = Command::new("git").arg("-C").arg(root).args(arguments).output().unwrap();
  assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Writes a file and commits everything.
fn commit(root: &Path, file: &str, text: &str, message: &str) {
  fs::write(root.join(file), text).unwrap();
  git(root, &["add", "-A"]);
  git(root, &["commit", "-qm", message]);
}

/// `main` and `topic` that changed the same line of `a.txt`, with `main` checked out.
fn conflicting() -> (TempDir, PathBuf) {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  git(&root, &["init", "-qb", "main"]);
  for (key, value) in [("user.name", "Test"), ("user.email", "test@example.invalid"), ("commit.gpgsign", "false"), ("core.autocrlf", "false")] {
    git(&root, &["config", key, value]);
  }
  commit(&root, "a.txt", "one\nbase\nthree\n", "base");
  git(&root, &["switch", "-qc", "topic"]);
  commit(&root, "a.txt", "one\ntopic\nthree\n", "topic change");
  git(&root, &["switch", "-q", "main"]);
  commit(&root, "a.txt", "one\nmain\nthree\n", "main change");
  (folder, root)
}

/// Sends an action as the phone writes it.
fn ask(root: &Path, action: Value) -> Result<Value, String> {
  repository(root, &serde_json::from_value::<RepositoryAction>(action).unwrap(), &[])
}

/// The answer to an action that has to work.
fn done(root: &Path, action: Value) -> Value {
  ask(root, action).unwrap()
}

/// A merge or rebase request for `topic`, naming what a comparison showed.
fn combine(root: &Path, action: &str) -> Value {
  let compared = done(root, json!({ "action": "compare", "branch": "topic" }));
  json!({ "action": action, "branch": "topic", "current": "main", "head": compared["head"], "target": compared["target"] })
}

/// Resolves `a.txt` with a text, naming the token and revision it was read with.
fn resolve(root: &Path, text: &str) -> Result<Value, String> {
  let file = done(root, json!({ "action": "conflict", "path": "a.txt" }));
  ask(root, json!({ "action": "resolve", "path": "a.txt", "token": file["token"], "revision": file["revision"], "choice": "text", "text": text }))
}

/// Everything an abort has to leave as it was.
fn snapshot(root: &Path) -> (String, String, String, String, String) {
  (
    git(root, &["rev-parse", "HEAD"]),
    git(root, &["symbolic-ref", "HEAD"]),
    git(root, &["status", "--porcelain=v2"]),
    fs::read_to_string(root.join("a.txt")).unwrap(),
    fs::read_to_string(root.join("notes.txt")).unwrap_or_default(),
  )
}

/// The graph lists the commits of both branches with their lanes, and bookmarked ones alone when asked.
#[test]
fn lists_the_graph_and_bookmarks() {
  let (_folder, root) = conflicting();
  let graph = done(&root, json!({ "action": "graph" }));
  assert_eq!(graph["rows"].as_array().unwrap().len(), 3);
  assert_eq!(graph["more"], false);
  assert!(graph["rows"].as_array().unwrap().iter().any(|row| row["lane"] == 1));
  let later = done(&root, json!({ "action": "graph", "offset": 2 }));
  assert_eq!(later["rows"].as_array().unwrap().len(), 1);
  assert_eq!(later["stamp"], graph["stamp"]);
  let marked = git(&root, &["rev-parse", "topic"]);
  let only = serde_json::from_value(json!({ "action": "graph", "bookmarked": true })).unwrap();
  let rows = repository(&root, &only, std::slice::from_ref(&marked)).unwrap();
  assert_eq!(rows["rows"].as_array().unwrap().len(), 1);
  assert_eq!(rows["rows"][0]["id"], marked.as_str());
  let found = done(&root, json!({ "action": "search", "query": "TOPIC" }));
  assert_eq!(found["commits"][0]["id"], marked.as_str());
  let detail = done(&root, json!({ "action": "commit", "commit": marked }));
  assert_eq!(detail["files"][0]["path"], "a.txt");
}

/// A switch refuses a stale screen and uncommitted changes nobody decided about, and a comparison names the conflicts.
#[test]
fn creates_switches_and_compares() {
  let (_folder, root) = conflicting();
  let compared = done(&root, json!({ "action": "compare", "branch": "topic" }));
  assert_eq!((compared["ahead"].as_u64(), compared["behind"].as_u64()), (Some(1), Some(1)));
  assert_eq!(compared["conflicts"], json!(["a.txt"]));

  fs::write(root.join("notes.txt"), "mine\n").unwrap();
  assert!(ask(&root, json!({ "action": "switch", "name": "topic", "current": "other" })).is_err());
  assert!(ask(&root, json!({ "action": "switch", "name": "topic", "current": "main" })).is_err());
  let list = done(&root, json!({ "action": "switch", "name": "topic", "current": "main", "carry": "leave" }));
  assert_eq!(list["current"], "topic");
  assert!(!root.join("notes.txt").exists());
  let list = done(&root, json!({ "action": "create", "name": "next", "carry": "bring" }));
  assert_eq!(list["current"], "next");
  assert!(ask(&root, json!({ "action": "create", "name": "next", "carry": "bring" })).is_err());
}

/// A conflict is read in its three versions, refused while markers or stale names remain, resolved and committed.
#[test]
fn resolves_a_merge_conflict() {
  let (_folder, root) = conflicting();
  let state = done(&root, combine(&root, "merge"));
  assert_eq!(state["operation"], "merge");
  assert_eq!(state["files"][0]["path"], "a.txt");

  let file = done(&root, json!({ "action": "conflict", "path": "a.txt" }));
  assert_eq!(file["base"], "one\nbase\nthree\n");
  assert_eq!(file["ours"], "one\nmain\nthree\n");
  assert_eq!(file["theirs"], "one\ntopic\nthree\n");
  assert!(file["result"].as_str().unwrap().contains("<<<<<<<"));
  assert!(resolve(&root, file["result"].as_str().unwrap()).is_err());
  assert!(ask(&root, json!({ "action": "step", "token": state["token"], "step": "continue" })).is_err());
  assert!(ask(&root, json!({ "action": "conflict", "path": "../a.txt" })).is_err());

  // The file changed on the computer after the phone read it.
  fs::write(root.join("a.txt"), "edited here\n").unwrap();
  let stale = json!({ "action": "resolve", "path": "a.txt", "token": file["token"], "revision": file["revision"], "choice": "ours" });
  assert!(ask(&root, stale).is_err());

  let state = resolve(&root, "one\nboth\nthree\n").unwrap();
  assert_eq!(state["files"], json!([]));
  let state = done(&root, json!({ "action": "step", "token": state["token"], "step": "continue" }));
  assert_eq!(state["operation"], "none");
  assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "one\nboth\nthree\n");
  assert_eq!(git(&root, &["rev-list", "--parents", "-n1", "HEAD"]).split(' ').count(), 3);
}

/// Aborting a half-resolved merge or a rebase puts back the branch, the files and the uncommitted work.
#[test]
fn aborts_with_the_original_state_preserved() {
  for action in ["merge", "rebase"] {
    let (_folder, root) = conflicting();
    // Work that does not stand in the way of a merge; a rebase wants tracked files clean, so it is untracked.
    fs::write(root.join("notes.txt"), "mine\n").unwrap();
    let before = snapshot(&root);
    let state = done(&root, combine(&root, action));
    assert_eq!(state["operation"], action);
    assert_eq!(state["branch"], "main");
    let state = resolve(&root, "half\n").unwrap();
    let state = done(&root, json!({ "action": "step", "token": state["token"], "step": "abort" }));
    assert_eq!(state["operation"], "none");
    assert_eq!(snapshot(&root), before, "{action}");
  }
}

/// A rebase that stops again at the next commit answers with the new conflicts, and an old token does nothing.
#[test]
fn continues_a_rebase_over_several_conflicts() {
  let (_folder, root) = conflicting();
  commit(&root, "a.txt", "one\nmain again\nthree\n", "second main change");
  let first = done(&root, combine(&root, "rebase"));
  assert_eq!(first["operation"], "rebase");
  let resolved = resolve(&root, "one\nfirst\nthree\n").unwrap();
  let second = done(&root, json!({ "action": "step", "token": resolved["token"], "step": "continue" }));
  assert_eq!(second["operation"], "rebase");
  assert_eq!(second["files"][0]["path"], "a.txt");
  assert_ne!(second["token"], first["token"]);
  assert!(ask(&root, json!({ "action": "step", "token": first["token"], "step": "abort" })).is_err());
  let resolved = resolve(&root, "one\nsecond\nthree\n").unwrap();
  let state = done(&root, json!({ "action": "step", "token": resolved["token"], "step": "continue" }));
  assert_eq!(state["operation"], "none");
  assert_eq!(git(&root, &["symbolic-ref", "--short", "HEAD"]), "main");
}

/// Windows line endings survive a resolution, and taking a side that deleted the file deletes it.
#[test]
fn keeps_line_endings_and_takes_a_deletion() {
  let (_folder, root) = conflicting();
  done(&root, combine(&root, "merge"));
  fs::write(root.join("a.txt"), "<<<<<<< HEAD\r\nmain\r\n=======\r\ntopic\r\n>>>>>>> topic\r\n").unwrap();
  resolve(&root, "both\nlines\n").unwrap();
  assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "both\r\nlines\r\n");

  let (_folder, root) = conflicting();
  git(&root, &["switch", "-q", "topic"]);
  git(&root, &["rm", "-q", "a.txt"]);
  git(&root, &["commit", "-qm", "remove"]);
  git(&root, &["switch", "-q", "main"]);
  done(&root, combine(&root, "merge"));
  let file = done(&root, json!({ "action": "conflict", "path": "a.txt" }));
  assert_eq!(file["kind"], "deleted_by_them");
  let take = json!({ "action": "resolve", "path": "a.txt", "token": file["token"], "revision": file["revision"], "choice": "theirs" });
  done(&root, take);
  assert!(!root.join("a.txt").exists());
}

/// The names of an answer's fields, those of the first entry of its lists included.
fn fields(value: &Value, path: &str, into: &mut Vec<String>) {
  match value {
    Value::Object(object) => {
      for (name, inner) in object {
        let path = format!("{path}.{name}");
        fields(inner, &path, into);
        into.push(path);
      }
    }
    Value::Array(list) => {
      if let Some(first @ Value::Object(_)) = list.first() {
        fields(first, path, into);
      }
    }
    _ => {}
  }
}

/// The answers have the fields the mobile app is tested to read, in `fixtures/repository.json`.
#[test]
fn answers_in_the_shape_the_phone_reads() {
  let expected: Value = serde_json::from_str(include_str!("fixtures/repository.json")).unwrap();
  let (_folder, root) = conflicting();
  let head = git(&root, &["rev-parse", "HEAD"]);
  let same = |name: &str, answer: Value| {
    let (mut sent, mut read) = (Vec::new(), Vec::new());
    fields(&answer, "", &mut sent);
    fields(&expected[name], "", &mut read);
    sent.sort();
    read.sort();
    assert_eq!(sent, read, "{name}");
  };
  same("graph", done(&root, json!({ "action": "graph" })));
  same("search", done(&root, json!({ "action": "search", "query": "change" })));
  same("commit", done(&root, json!({ "action": "commit", "commit": head })));
  same("branches", done(&root, json!({ "action": "branches" })));
  let mut compared = done(&root, json!({ "action": "compare", "branch": "topic" }));
  // The fixture's list of commits only here is empty.
  compared["ahead_commits"] = json!([]);
  same("compare", compared);
  same("operation", done(&root, combine(&root, "merge")));
  same("conflict", done(&root, json!({ "action": "conflict", "path": "a.txt" })));
}

/// The branch and commit a phone shows, which every change of history names.
fn shown(root: &Path, action: &str, commit: &str) -> Value {
  json!({ "action": action, "commit": commit, "current": "main", "head": git(root, &["rev-parse", "HEAD"]) })
}

/// A phone reverts, copies and takes back commits, and renames and deletes a branch.
#[test]
fn changes_history_and_branches() {
  let (_folder, root) = conflicting();
  commit(&root, "b.txt", "b\n", "add b");
  let added = git(&root, &["rev-parse", "HEAD"]);

  done(&root, shown(&root, "revert", &added));
  assert!(!root.join("b.txt").exists());
  let reverted = git(&root, &["rev-parse", "HEAD"]);
  done(&root, json!({ "action": "undo_commit", "commit": reverted }));
  assert_eq!(git(&root, &["rev-parse", "HEAD"]), added);
  git(&root, &["reset", "-q", "--hard"]);

  let mut reset = shown(&root, "reset", &added);
  reset["mode"] = json!("soft");
  done(&root, reset);

  done(&root, json!({ "action": "rename_branch", "name": "topic", "to": "other" }));
  done(&root, json!({ "action": "delete_branch", "name": "other" }));
  assert_eq!(git(&root, &["branch", "--format=%(refname:short)"]), "main");
}

/// A screen that is out of date changes nothing.
#[test]
fn refuses_history_changes_from_an_old_screen() {
  let (_folder, root) = conflicting();
  let head = git(&root, &["rev-parse", "HEAD"]);
  let old = json!({ "action": "revert", "commit": head, "current": "main", "head": git(&root, &["rev-parse", "topic"]) });
  assert!(ask(&root, old).is_err());
  assert_eq!(git(&root, &["rev-parse", "HEAD"]), head);
}
