//! The work of conversations is put onto one branch, committed or not, with conflicts resolved before anything moves.

mod common;

use std::{fs, path::Path, path::PathBuf, process::Command};
use ws_git::{discard_work, has_branch, prepare_combination, prepare_work_commit, FolderWatch, Part, Source, ThreadWork};

/// Runs `git` in the folder, fails the test when it does and returns what it printed.
fn git(root: &Path, arguments: &[&str]) -> String {
  let output = Command::new("git").args(arguments).current_dir(root).output().unwrap();
  assert!(output.status.success(), "{arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8(output.stdout).unwrap().trim_end().to_owned()
}

/// Ten numbered lines, with some replaced.
fn lines(changed: &[(usize, &str)]) -> String {
  (1..=10).map(|line| changed.iter().find(|(at, _)| *at == line).map_or_else(|| format!("{line}\n"), |(_, text)| format!("{text}\n"))).collect()
}

/// A repository on `main` with one committed file and a branch `ticket` that changes line 9 of it.
fn repository() -> tempfile::TempDir {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path();
  git(root, &["init", "-q", "--initial-branch=main"]);
  for (name, value) in [("user.name", "Test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false"), ("core.autocrlf", "false")] {
    git(root, &["config", name, value]);
  }
  fs::write(root.join("shared.txt"), lines(&[])).unwrap();
  git(root, &["add", "."]);
  git(root, &["commit", "-qm", "start"]);
  common::trust(root);
  git(root, &["switch", "-qc", "ticket"]);
  fs::write(root.join("shared.txt"), lines(&[(9, "ticket")])).unwrap();
  git(root, &["commit", "-qam", "Ticket work"]);
  git(root, &["switch", "-q", "main"]);
  folder
}

/// Makes a change in the folder and returns it as the part of one conversation.
fn change(watch: &mut FolderWatch, root: &Path, file: &str, text: &str) -> Vec<Part> {
  fs::write(root.join(file), text).unwrap();
  watch.claim(None).unwrap()
}

/// Commits the parts to a branch that is not checked out.
fn commit(root: &Path, branch: &str, parts: &[Part]) {
  prepare_work_commit(root, branch, parts, &[]).unwrap().commit.unwrap().publish(root, "Add the work", "").unwrap();
}

/// A source with a branch that goes away and changes that are not committed.
fn source(branch: &str, parts: Vec<Part>) -> Source {
  Source { branch: Some((branch.into(), "main".into())), parts, remove: true }
}

#[test]
fn committed_and_uncommitted_work_moves_onto_an_existing_branch() {
  let folder = repository();
  let root = folder.path();
  let mut watch = FolderWatch::begin(root).unwrap();
  let committed = change(&mut watch, root, "shared.txt", &lines(&[(2, "mine")]));
  commit(root, "gc-1", &committed);
  let pending = change(&mut watch, root, "new.txt", "pending\n");
  fs::write(root.join("own.txt"), "the user's\n").unwrap();

  let combination = prepare_combination(root, "ticket", &[source("gc-1", pending)]).unwrap();
  assert!(combination.to_resolve().is_empty());
  assert_eq!(combination.files, [PathBuf::from("new.txt"), PathBuf::from("shared.txt")]);
  assert_eq!(combination.removed, ["gc-1"]);
  assert!(has_branch(root, "gc-1"), "preparing changes nothing");

  assert_eq!(combination.publish(root, "Move the work").unwrap(), None);
  assert_eq!(git(root, &["show", "ticket:shared.txt"]) + "\n", lines(&[(2, "mine"), (9, "ticket")]));
  assert_eq!(git(root, &["show", "ticket:new.txt"]), "pending");
  assert!(!has_branch(root, "gc-1"));
  assert_eq!(git(root, &["branch", "--show-current"]), "main");
  // The folder is as it was.
  assert_eq!(fs::read_to_string(root.join("shared.txt")).unwrap(), lines(&[(2, "mine")]));
  assert_eq!(fs::read_to_string(root.join("own.txt")).unwrap(), "the user's\n");
}

#[test]
fn a_conflict_is_resolved_before_anything_moves() {
  let folder = repository();
  let root = folder.path();
  let mut watch = FolderWatch::begin(root).unwrap();
  let committed = change(&mut watch, root, "shared.txt", &lines(&[(9, "mine")]));
  commit(root, "gc-1", &committed);
  let before = git(root, &["rev-parse", "ticket"]);

  let combination = prepare_combination(root, "ticket", &[source("gc-1", Vec::new())]).unwrap();
  assert_eq!(combination.to_resolve(), [PathBuf::from("shared.txt")]);
  combination.write_conflicts(root).unwrap();
  let marked = root.join(&combination.folder).join("shared.txt");
  assert!(fs::read_to_string(&marked).unwrap().contains("<<<<<<< ticket"));
  assert!(combination.publish(root, "Move the work").unwrap_err().contains("not resolved"));
  assert_eq!(git(root, &["rev-parse", "ticket"]), before);
  assert!(has_branch(root, "gc-1"));

  // Cancelling leaves no trace.
  combination.cancel(root).unwrap();
  assert!(!marked.exists());
  assert_eq!(git(root, &["status", "--porcelain"]), " M shared.txt");

  combination.write_conflicts(root).unwrap();
  fs::write(&marked, lines(&[(9, "both")])).unwrap();
  assert_eq!(combination.publish(root, "Move the work").unwrap(), None);
  assert_eq!(git(root, &["show", "ticket:shared.txt"]) + "\n", lines(&[(9, "both")]));
  // The folder showed the thread's version, which now is the resolved one.
  assert_eq!(fs::read_to_string(root.join("shared.txt")).unwrap(), lines(&[(9, "both")]));
  assert!(!marked.exists() && !has_branch(root, "gc-1"));
}

#[test]
fn several_sources_take_identical_changes_once() {
  let folder = repository();
  let root = folder.path();
  let mut watch = FolderWatch::begin(root).unwrap();
  let first = change(&mut watch, root, "shared.txt", &lines(&[(2, "same")]));
  commit(root, "gc-1", &first);
  commit(root, "gc-2", &first);
  let more = change(&mut watch, root, "shared.txt", &lines(&[(2, "same"), (5, "more")]));

  let combination = prepare_combination(root, "gc-1", &[source("gc-2", more)]).unwrap();
  assert!(combination.to_resolve().is_empty());
  combination.publish(root, "Move the work").unwrap();
  assert_eq!(git(root, &["show", "gc-1:shared.txt"]) + "\n", lines(&[(2, "same"), (5, "more")]));
  assert!(!has_branch(root, "gc-2"));
}

#[test]
fn the_base_and_a_diverged_branch_are_refused_and_a_remote_one_is_continued() {
  let folder = repository();
  let root = folder.path();
  assert!(prepare_combination(root, "main", &[Source::default()]).unwrap_err().contains("based on"));

  // `origin` is ahead of the local branch.
  let local = git(root, &["rev-parse", "ticket"]);
  git(root, &["switch", "-q", "ticket"]);
  fs::write(root.join("remote.txt"), "remote\n").unwrap();
  git(root, &["add", "remote.txt"]);
  git(root, &["commit", "-qm", "Remote work"]);
  git(root, &["update-ref", "refs/remotes/origin/ticket", "HEAD"]);
  git(root, &["switch", "-q", "main"]);
  git(root, &["branch", "-qf", "ticket", &local]);
  let mut watch = FolderWatch::begin(root).unwrap();
  let pending = change(&mut watch, root, "new.txt", "mine\n");
  let combination = prepare_combination(root, "ticket", &[Source { parts: pending, ..Source::default() }]).unwrap();
  combination.publish(root, "Move the work").unwrap();
  assert_eq!(git(root, &["show", "ticket:remote.txt"]), "remote");
  assert_eq!(git(root, &["show", "ticket:new.txt"]), "mine");

  // Commits on both sides.
  git(root, &["update-ref", "refs/remotes/origin/ticket", "main"]);
  git(root, &["commit", "-qm", "Other", "--allow-empty"]);
  git(root, &["update-ref", "refs/remotes/origin/ticket", "main"]);
  assert!(prepare_combination(root, "ticket", &[Source::default()]).unwrap_err().contains("both have commits"));
}

#[test]
fn discarding_takes_an_adopted_branch_back_to_where_it_was() {
  let folder = repository();
  let root = folder.path();
  let before = git(root, &["rev-parse", "ticket"]);
  let mut watch = FolderWatch::begin(root).unwrap();
  let pending = change(&mut watch, root, "new.txt", "mine\n");
  prepare_combination(root, "ticket", &[Source { parts: pending, ..Source::default() }]).unwrap().publish(root, "Move the work").unwrap();

  let work = ThreadWork { branch: Some(("ticket".into(), "main".into())), adopted: Some(before.clone()), ..Default::default() };
  let done = discard_work(root, &work, "thread").unwrap();
  assert_eq!(done.done.rewound_branch.as_deref(), Some("ticket"));
  assert_eq!(git(root, &["rev-parse", "ticket"]), before);
  assert!(!root.join("new.txt").exists());
}
