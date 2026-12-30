//! What a phone is shown of parallel work: the lines with their parent, cost and review state, where a conversation works, the
//! linked worktrees of a repository and what a branch holds at one commit. Worktrees are only made in temporary repositories.

use serde_json::{json, Value};
use std::{fs, path::Path, path::PathBuf, process::Command};
use ws_conversation::{Conversation, Item, WorkBranch};
use ws_remote::{branch_review, task_line, workspace, worktrees, Identity, PATCH_LIMIT};

/// Runs Git in `folder` and expects it to succeed.
fn git(folder: &Path, args: &[&str]) {
  let identity = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"];
  let output = Command::new("git").arg("-C").arg(folder).args(identity).args(args).output().unwrap();
  assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
}

/// A repository with one committed file on `main`, inside a temporary folder.
fn repository() -> (tempfile::TempDir, PathBuf) {
  let folder = tempfile::tempdir().unwrap();
  let main = folder.path().join("main");
  fs::create_dir(&main).unwrap();
  git(&main, &["init", "--initial-branch=main"]);
  fs::write(main.join("notes.txt"), "one\n").unwrap();
  git(&main, &["add", "."]);
  git(&main, &["commit", "-m", "First"]);
  (folder, main)
}

#[test]
fn a_line_names_its_parent_cost_and_review() {
  let mut conversation = Conversation::new("/sample".into(), "/sample".into(), "assistant");
  conversation.items.push(Item::User { text: "Do it".into(), at: 1 });
  let line = task_line(&conversation, "Task", "Sample");
  assert_eq!(line["parent"], Value::Null);
  // Nothing was reported, which is not the same as free.
  assert_eq!(line["cost"], Value::Null);
  assert_eq!(line["review"], Value::Null);
  conversation.started_by = Some("parent-1".into());
  (conversation.session_cost, conversation.earlier_cost) = (Some(0.5), 0.25);
  conversation.branch =
    Some(WorkBranch { name: "s-1".into(), base: "main".into(), merged: false, pushed: true, pull_request: Some(4), aside: false });
  let line = task_line(&conversation, "Task", "Sample");
  assert_eq!(line["parent"], "parent-1");
  assert_eq!(line["cost"], 0.75);
  assert_eq!(line["status"], "pull_request");
  assert_eq!(line["review"], json!({ "branch": "s-1", "base": "main", "pushed": true, "pull_request": 4 }));
}

#[test]
fn worktrees_are_listed_with_their_state_and_named_only_when_listed() {
  let (folder, main) = repository();
  let open = folder.path().join("open");
  let other = folder.path().join("other");
  git(&main, &["worktree", "add", "-b", "open", open.to_str().unwrap()]);
  git(&main, &["worktree", "add", "-b", "other", other.to_str().unwrap()]);
  fs::write(other.join("notes.txt"), "changed\n").unwrap();
  let answer = worktrees(&main, std::slice::from_ref(&open)).unwrap();
  let listed = answer["worktrees"].as_array().unwrap();
  assert_eq!(listed.len(), 2);
  assert_eq!(listed[0]["name"], "open");
  assert_eq!(listed[0]["project"], open.to_string_lossy().as_ref());
  assert_eq!(listed[0]["changed"], 0);
  assert_eq!(listed[1]["project"], Value::Null);
  assert_eq!(listed[1]["branch"], "other");
  assert_eq!(listed[1]["changed"], 1);
  assert_eq!(workspace(&main, &open)["kind"], "worktree");
  assert_eq!(workspace(&main, &main)["kind"], "project");
  // A folder that was removed outside the app is said to be gone, and its state is not guessed.
  fs::remove_dir_all(&other).unwrap();
  let answer = worktrees(&main, &[]).unwrap();
  assert_eq!(answer["worktrees"][1]["missing"], true);
  assert_eq!(answer["worktrees"][1]["changed"], Value::Null);
  assert_eq!(workspace(&main, &other)["kind"], "missing");
}

#[test]
fn a_review_names_the_commit_it_read_and_bounds_the_patch() {
  let (_folder, main) = repository();
  git(&main, &["switch", "-c", "work"]);
  fs::write(main.join("notes.txt"), "two\n").unwrap();
  fs::write(main.join("large.txt"), "line of text\n".repeat(PATCH_LIMIT / 10)).unwrap();
  git(&main, &["add", "."]);
  git(&main, &["commit", "-m", "Work"]);
  git(&main, &["switch", "main"]);
  let review = branch_review(&main, "work", "main", Some("notes.txt")).unwrap();
  assert_eq!(review["revision"], ws_git::branch_tip(&main, "work").unwrap().as_str());
  assert_eq!(review["commits"], 1);
  assert_eq!(review["files"].as_array().unwrap().len(), 2);
  assert!(review["patch"]["text"].as_str().unwrap().contains("+two"));
  assert_eq!(review["patch"]["truncated"], false);
  let large = branch_review(&main, "work", "main", Some("large.txt")).unwrap();
  assert_eq!(large["patch"]["truncated"], true);
  assert_eq!(large["patch"]["text"].as_str().unwrap().chars().count(), PATCH_LIMIT);
  // A file the branch does not change is not read, however its path is written.
  let outside = branch_review(&main, "work", "main", Some("../main/notes.txt")).unwrap();
  assert_eq!(outside["patch"]["text"], "");
  assert!(branch_review(&main, "gone", "main", None).is_err());
}

#[test]
fn merging_is_off_until_it_is_switched_on_also_for_an_earlier_identity() {
  let folder = tempfile::tempdir().unwrap();
  let path = folder.path().join("remote.json");
  Identity::generate(7).unwrap().save(&path).unwrap();
  let mut saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
  saved.as_object_mut().unwrap().remove("merge");
  fs::write(&path, saved.to_string()).unwrap();
  assert!(!Identity::load_or_create(&path, 7).unwrap().merge);
}
