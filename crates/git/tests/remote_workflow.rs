//! Uses local remotes to exercise pull, push, hooks, conflicts, and tracking branches.

mod common;

use std::{fs, path::Path, path::PathBuf, process::Command};

fn git(dir: &Path, arguments: &[&str]) -> String {
  let output = Command::new("git")
    .arg("-C")
    .arg(dir)
    .args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"])
    .args(arguments)
    .output()
    .unwrap();
  assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// A bare "origin" and two clones of it (`mine` is the project, `other` is a teammate), all in one temporary folder.
struct Remote {
  root: PathBuf,
  mine: PathBuf,
  other: PathBuf,
}

impl Remote {
  fn new(name: &str) -> Self {
    let root = std::env::temp_dir().join(format!("ws-remote-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "--bare", "--initial-branch=main", "origin.git"]);
    let origin = root.join("origin.git");
    let seed = root.join("seed");
    git(&root, &["clone", origin.to_str().unwrap(), "seed"]);
    git(&seed, &["checkout", "-b", "main"]);
    fs::write(seed.join("a.txt"), "one\ntwo\nthree\n").unwrap();
    git(&seed, &["add", "."]);
    git(&seed, &["commit", "-m", "first"]);
    git(&seed, &["push", "-u", "origin", "main"]);
    git(&root, &["clone", origin.to_str().unwrap(), "mine"]);
    git(&root, &["clone", origin.to_str().unwrap(), "other"]);
    common::trust(&root.join("mine"));
    common::trust(&root.join("other"));
    // The library reads the identity from the repository: CI machines have none of their own.
    for clone in ["mine", "other"] {
      git(&root.join(clone), &["config", "user.name", "Test"]);
      git(&root.join(clone), &["config", "user.email", "test@example.com"]);
    }
    Self { mine: root.join("mine"), other: root.join("other"), root }
  }
}

impl Drop for Remote {
  fn drop(&mut self) {
    let _ = fs::remove_dir_all(&self.root);
  }
}

fn commit_file(dir: &Path, file: &str, text: &str, message: &str) {
  fs::write(dir.join(file), text).unwrap();
  git(dir, &["add", "."]);
  git(dir, &["commit", "-m", message]);
}

#[test]
fn pull_fast_forwards_when_only_the_remote_has_new_commits() {
  let remote = Remote::new("fast-forward");
  commit_file(&remote.other, "b.txt", "b", "teammate");
  git(&remote.other, &["push"]);
  ws_git::fetch(&remote.mine, None, |_| {}).unwrap();
  let sync = ws_git::summary(&remote.mine).unwrap().sync.unwrap();
  assert_eq!((sync.ahead, sync.behind), (0, 1));
  ws_git::pull(&remote.mine, None, |_| {}).unwrap();
  assert!(remote.mine.join("b.txt").exists());
  let sync = ws_git::summary(&remote.mine).unwrap().sync.unwrap();
  assert_eq!((sync.ahead, sync.behind), (0, 0));
}

#[test]
fn pull_merges_when_both_sides_have_new_commits_like_github_desktop() {
  let remote = Remote::new("diverged");
  commit_file(&remote.other, "b.txt", "b", "teammate");
  git(&remote.other, &["push"]);
  commit_file(&remote.mine, "c.txt", "c", "mine");
  ws_git::fetch(&remote.mine, None, |_| {}).unwrap();
  let sync = ws_git::summary(&remote.mine).unwrap().sync.unwrap();
  assert_eq!((sync.ahead, sync.behind), (1, 1));

  ws_git::pull(&remote.mine, None, |_| {}).unwrap();

  assert!(remote.mine.join("b.txt").exists() && remote.mine.join("c.txt").exists());
  let sync = ws_git::summary(&remote.mine).unwrap().sync.unwrap();
  assert_eq!((sync.ahead, sync.behind), (2, 0), "my commit and the merge commit are still to push");
  assert_eq!(git(&remote.mine, &["rev-list", "--parents", "-n", "1", "HEAD"]).split(' ').count(), 3, "HEAD is a merge commit");
}

#[test]
fn a_conflicting_pull_leaves_a_merge_to_resolve() {
  let remote = Remote::new("conflict");
  commit_file(&remote.other, "a.txt", "one\nTEAMMATE\nthree\n", "teammate edit");
  git(&remote.other, &["push"]);
  commit_file(&remote.mine, "a.txt", "one\nMINE\nthree\n", "my edit");

  let error = ws_git::pull(&remote.mine, None, |_| {}).unwrap_err();

  assert!(error.to_lowercase().contains("conflict"), "{error}");
  let summary = ws_git::summary(&remote.mine).unwrap();
  assert_eq!(summary.operation, ws_git::Operation::Merge);
  let state = ws_git::read_merge(&remote.mine).unwrap();
  assert_eq!(state.files.len(), 1);
  assert_eq!(state.files[0].path, "a.txt");
}

#[test]
fn pull_with_local_changes_that_do_not_overlap_keeps_them() {
  let remote = Remote::new("dirty");
  commit_file(&remote.other, "b.txt", "b", "teammate");
  git(&remote.other, &["push"]);
  fs::write(remote.mine.join("a.txt"), "one\ntwo\nthree\nfour\n").unwrap();
  ws_git::fetch(&remote.mine, None, |_| {}).unwrap();

  ws_git::pull(&remote.mine, None, |_| {}).unwrap();

  assert!(remote.mine.join("b.txt").exists());
  assert_eq!(fs::read_to_string(remote.mine.join("a.txt")).unwrap(), "one\ntwo\nthree\nfour\n");
}

#[test]
fn a_pull_over_overlapping_local_changes_names_the_files_and_can_stash_them_around_the_pull() {
  let remote = Remote::new("dirty-overlap");
  commit_file(&remote.other, "a.txt", "one\ntwo\nthree\nteammate\n", "teammate");
  git(&remote.other, &["push"]);
  fs::write(remote.mine.join("a.txt"), "one\ntwo\nthree\nmine\n").unwrap();
  ws_git::fetch(&remote.mine, None, |_| {}).unwrap();

  let error = ws_git::pull(&remote.mine, None, |_| {}).unwrap_err();
  assert!(error.contains(ws_git::LOCAL_CHANGES_IN_THE_WAY) && error.contains("\n• a.txt"), "{error}");

  // The teammate's edit and mine touch the same line: the changes cannot come back, but nothing is lost.
  let error = ws_git::pull_over_local_changes(&remote.mine, None, |_| {}).unwrap_err();
  assert!(error.contains("stash"), "{error}");
  assert!(ws_git::has_stash(&remote.mine, "main"));
}

#[test]
fn pulling_over_local_changes_puts_them_back_after_the_pull() {
  let remote = Remote::new("dirty-stash");
  commit_file(&remote.other, "a.txt", "teammate\ntwo\nthree\n", "teammate");
  git(&remote.other, &["push"]);
  fs::write(remote.mine.join("a.txt"), "one\ntwo\nthree\nmine\n").unwrap();
  ws_git::fetch(&remote.mine, None, |_| {}).unwrap();

  ws_git::pull_over_local_changes(&remote.mine, None, |_| {}).unwrap();

  assert_eq!(fs::read_to_string(remote.mine.join("a.txt")).unwrap(), "teammate\ntwo\nthree\nmine\n");
  assert!(!ws_git::has_stash(&remote.mine, "main"));
}

#[test]
fn pulling_over_staged_local_changes_puts_them_back_even_when_the_index_no_longer_fits() {
  let remote = Remote::new("dirty-staged");
  commit_file(&remote.other, "a.txt", "teammate\ntwo\nthree\n", "teammate");
  git(&remote.other, &["push"]);
  fs::write(remote.mine.join("a.txt"), "one\ntwo\nthree\nmine\n").unwrap();
  git(&remote.mine, &["add", "a.txt"]);
  ws_git::fetch(&remote.mine, None, |_| {}).unwrap();

  ws_git::pull_over_local_changes(&remote.mine, None, |_| {}).unwrap();

  assert_eq!(fs::read_to_string(remote.mine.join("a.txt")).unwrap(), "teammate\ntwo\nthree\nmine\n");
  assert!(!ws_git::has_stash(&remote.mine, "main"));
}

/// A pull request is offered only for commits the default branch lacks, never for the default branch itself.
#[test]
fn only_a_branch_with_its_own_commits_has_something_to_merge() {
  let remote = Remote::new("mergeable");
  let mergeable = || ws_git::summary(&remote.mine).unwrap().sync.unwrap().mergeable;
  // The default branch is the one the remote's HEAD names, whatever it is called.
  git(&remote.mine, &["checkout", "-b", "develop"]);
  git(&remote.mine, &["push", "-u", "origin", "develop"]);
  git(&remote.mine, &["remote", "set-head", "origin", "develop"]);
  commit_file(&remote.mine, "d.txt", "d", "work on the default branch");
  assert!(!mergeable());

  git(&remote.mine, &["push"]);
  git(&remote.mine, &["checkout", "-b", "feature"]);
  assert!(!mergeable());

  commit_file(&remote.mine, "f.txt", "f", "feature work");
  assert!(mergeable());
}

#[test]
fn a_new_branch_is_published_by_the_first_push() {
  let remote = Remote::new("publish");
  ws_git::create_branch(&remote.mine, "feature").unwrap();
  commit_file(&remote.mine, "f.txt", "f", "feature work");
  let sync = ws_git::summary(&remote.mine).unwrap().sync.unwrap();
  assert!(!sync.upstream);

  ws_git::push(&remote.mine, None, |_| {}).unwrap();

  let sync = ws_git::summary(&remote.mine).unwrap().sync.unwrap();
  assert!(sync.upstream);
  assert_eq!((sync.ahead, sync.behind), (0, 0));
  assert!(git(&remote.root.join("origin.git"), &["branch", "--list", "feature"]).contains("feature"));
}

#[test]
fn remote_only_branches_are_listed_and_switching_creates_a_tracking_branch() {
  let remote = Remote::new("remote-branches");
  git(&remote.other, &["checkout", "-b", "teammate-work"]);
  commit_file(&remote.other, "t.txt", "t", "teammate branch");
  git(&remote.other, &["push", "-u", "origin", "teammate-work"]);
  ws_git::fetch(&remote.mine, None, |_| {}).unwrap();

  let entries = ws_git::branch_entries(&remote.mine).unwrap();
  let names: Vec<_> = entries.iter().map(|entry| (entry.name.as_str(), entry.remote.as_deref())).collect();
  assert_eq!(names, [("main", None), ("teammate-work", Some("origin"))]);

  ws_git::switch_branch(&remote.mine, "teammate-work").unwrap();

  assert_eq!(ws_git::summary(&remote.mine).unwrap().branch, "teammate-work");
  assert!(remote.mine.join("t.txt").exists());
  let sync = ws_git::summary(&remote.mine).unwrap().sync.unwrap();
  assert!(sync.upstream);
  assert_eq!((sync.ahead, sync.behind), (0, 0));
  assert!(ws_git::branch_entries(&remote.mine).unwrap().iter().all(|entry| entry.remote.is_none()));
}

#[test]
fn branches_say_when_they_last_changed_and_which_one_is_the_default() {
  let remote = Remote::new("branch-times");
  git(&remote.other, &["checkout", "-b", "teammate-work"]);
  commit_file(&remote.other, "t.txt", "t", "teammate branch");
  git(&remote.other, &["push", "-u", "origin", "teammate-work"]);
  ws_git::fetch(&remote.mine, None, |_| {}).unwrap();

  let entries = ws_git::branch_entries(&remote.mine).unwrap();
  let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
  assert!(
    entries.iter().all(|entry| entry.time.is_some_and(|time| (now - time).abs() < 600)),
    "the tip commit's time, for local and remote branches"
  );
  assert_eq!(entries.iter().filter(|entry| entry.default).map(|entry| entry.name.as_str()).collect::<Vec<_>>(), ["main"]);
}

#[test]
fn a_branch_is_renamed_and_deleted_but_not_the_one_checked_out() {
  let remote = Remote::new("rename-delete");
  ws_git::create_branch(&remote.mine, "old-name").unwrap();
  ws_git::switch_branch(&remote.mine, "main").unwrap();

  ws_git::rename_branch(&remote.mine, "old-name", "new-name").unwrap();
  assert!(ws_git::rename_branch(&remote.mine, "new-name", "main").unwrap_err().contains("already exists"));
  assert!(ws_git::rename_branch(&remote.mine, "new-name", "bad name").is_err());
  let names: Vec<_> = ws_git::branch_entries(&remote.mine).unwrap().into_iter().map(|entry| entry.name).collect();
  assert_eq!(names, ["main", "new-name"]);

  assert!(ws_git::delete_branch(&remote.mine, "main").unwrap_err().contains("cannot be deleted"));
  ws_git::delete_branch(&remote.mine, "new-name").unwrap();
  assert_eq!(ws_git::branch_entries(&remote.mine).unwrap().len(), 1);
}

#[test]
fn a_branch_is_deleted_on_the_remote_too() {
  let remote = Remote::new("delete-remote");
  ws_git::create_branch(&remote.mine, "gone").unwrap();
  commit_file(&remote.mine, "g.txt", "g", "work");
  ws_git::push(&remote.mine, None, |_| {}).unwrap();
  ws_git::switch_branch(&remote.mine, "main").unwrap();
  ws_git::delete_branch(&remote.mine, "gone").unwrap();

  ws_git::delete_remote_branch(&remote.mine, "origin", "gone", None, |_| {}).unwrap();

  assert!(git(&remote.root.join("origin.git"), &["branch", "--list", "gone"]).is_empty());
}

#[test]
fn leaving_changes_stashes_them_on_the_branch_and_they_can_be_restored() {
  let remote = Remote::new("leave");
  ws_git::create_branch(&remote.mine, "feature").unwrap();
  ws_git::switch_branch(&remote.mine, "main").unwrap();
  fs::write(remote.mine.join("a.txt"), "edited\n").unwrap();
  fs::write(remote.mine.join("new.txt"), "untracked").unwrap();

  ws_git::switch_branch_with(&remote.mine, "feature", ws_git::Changes::Leave).unwrap();

  let summary = ws_git::summary(&remote.mine).unwrap();
  assert_eq!(summary.branch, "feature");
  assert!(summary.changes.is_empty(), "the changes were set aside");
  assert!(ws_git::has_stash(&remote.mine, "main"));
  assert!(!ws_git::has_stash(&remote.mine, "feature"));

  ws_git::switch_branch_with(&remote.mine, "main", ws_git::Changes::Leave).unwrap();
  ws_git::restore_stash(&remote.mine, "main").unwrap();
  assert_eq!(fs::read_to_string(remote.mine.join("a.txt")).unwrap(), "edited\n");
  assert!(remote.mine.join("new.txt").exists());
  assert!(!ws_git::has_stash(&remote.mine, "main"));
}

#[test]
fn bringing_changes_applies_them_on_the_other_branch_even_when_they_would_collide() {
  let remote = Remote::new("bring");
  ws_git::create_branch(&remote.mine, "feature").unwrap();
  commit_file(&remote.mine, "a.txt", "one\ntwo\nthree\nfeature line\n", "feature edit");
  ws_git::switch_branch(&remote.mine, "main").unwrap();
  fs::write(remote.mine.join("b.txt"), "carried").unwrap();
  fs::write(remote.mine.join("a.txt"), "one\ntwo\nthree\nmain line\n").unwrap();
  assert!(ws_git::switch_branch(&remote.mine, "feature").unwrap_err().starts_with(ws_git::SWITCH_OVERWRITE));

  let error = ws_git::switch_branch_with(&remote.mine, "feature", ws_git::Changes::Bring).unwrap_err();

  assert!(error.contains("stay stashed on main"), "{error}");
  assert!(ws_git::has_stash(&remote.mine, "main"), "nothing was lost");

  ws_git::discard_stash(&remote.mine, "main").unwrap();
  assert!(!ws_git::has_stash(&remote.mine, "main"));
}

#[test]
fn bringing_changes_that_do_not_collide_carries_them_over() {
  let remote = Remote::new("bring-clean");
  ws_git::create_branch(&remote.mine, "feature").unwrap();
  ws_git::switch_branch(&remote.mine, "main").unwrap();
  fs::write(remote.mine.join("b.txt"), "carried").unwrap();

  ws_git::switch_branch_with(&remote.mine, "feature", ws_git::Changes::Bring).unwrap();

  assert_eq!(ws_git::summary(&remote.mine).unwrap().branch, "feature");
  assert_eq!(fs::read_to_string(remote.mine.join("b.txt")).unwrap(), "carried");
  assert!(!ws_git::has_stash(&remote.mine, "main"));
}

#[test]
fn merging_with_uncommitted_changes_that_do_not_overlap_works() {
  let remote = Remote::new("merge-dirty");
  ws_git::create_branch(&remote.mine, "feature").unwrap();
  commit_file(&remote.mine, "f.txt", "f", "feature work");
  ws_git::switch_branch(&remote.mine, "main").unwrap();
  fs::write(remote.mine.join("a.txt"), "one\ntwo\nthree\nlocal edit\n").unwrap();

  let outcome = ws_git::start_merge(&remote.mine, "feature", "main").unwrap();

  assert!(matches!(outcome, ws_git::MergeOutcome::Finished));
  assert!(remote.mine.join("f.txt").exists());
  assert_eq!(fs::read_to_string(remote.mine.join("a.txt")).unwrap(), "one\ntwo\nthree\nlocal edit\n");
}

#[test]
fn merging_over_uncommitted_changes_to_the_same_file_is_refused_and_loses_nothing() {
  let remote = Remote::new("merge-overlap");
  ws_git::create_branch(&remote.mine, "feature").unwrap();
  commit_file(&remote.mine, "a.txt", "one\ntwo\nthree\nfeature\n", "feature edit");
  ws_git::switch_branch(&remote.mine, "main").unwrap();
  fs::write(remote.mine.join("a.txt"), "one\ntwo\nthree\nmine\n").unwrap();

  let error = ws_git::start_merge(&remote.mine, "feature", "main").unwrap_err();

  assert!(error.contains("overwritten"), "{error}");
  assert!(error.contains("a.txt"), "the refusal names the file: {error}");
  assert_eq!(fs::read_to_string(remote.mine.join("a.txt")).unwrap(), "one\ntwo\nthree\nmine\n");
  assert_eq!(ws_git::summary(&remote.mine).unwrap().operation, ws_git::Operation::Idle);
}

#[cfg(unix)]
#[test]
fn a_hook_that_cannot_find_its_program_is_explained() {
  use std::os::unix::fs::PermissionsExt as _;
  let remote = Remote::new("hook");
  commit_file(&remote.mine, "f.txt", "f", "work");
  let hook = remote.mine.join(".git/hooks/pre-push");
  fs::write(&hook, "#!/bin/bash\ndefinitely-missing-program-xyz\n").unwrap();
  fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();

  let error = ws_git::push(&remote.mine, None, |_| {}).unwrap_err();

  assert!(error.contains("pre-push hook could not run `definitely-missing-program-xyz`"), "{error}");
  assert!(error.contains("PATH"));
}

#[cfg(unix)]
#[test]
fn a_configured_pre_push_hook_reports_stdout_and_can_block_the_push() {
  use std::os::unix::fs::PermissionsExt as _;

  let remote = Remote::new("hook-output");
  commit_file(&remote.mine, "f.txt", "f", "work");
  let hooks = remote.mine.join(".custom-hooks");
  fs::create_dir(&hooks).unwrap();
  git(&remote.mine, &["config", "core.hooksPath", ".custom-hooks"]);
  let hook = hooks.join("pre-push");
  fs::write(
    &hook,
    "#!/bin/sh\nread -r local_ref local_oid remote_ref remote_oid || exit 2\nprintf 'Check failed for %s\\n' \"$local_ref\"\nexit 1\n",
  )
  .unwrap();
  fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();

  let mut progress = Vec::new();
  let error = ws_git::push(&remote.mine, None, |line| progress.push(line.to_string())).unwrap_err();

  let diagnostic = "Check failed for refs/heads/main";
  assert!(progress.iter().any(|line| line == diagnostic), "{progress:?}");
  assert!(error.contains(diagnostic), "{error}");
  assert_eq!(ws_git::summary(&remote.mine).unwrap().sync.unwrap().ahead, 1);
}

#[test]
fn branch_stashes_survive_subsequent_stashes_and_a_no_op() {
  let remote = Remote::new("multiple-stashes");
  let path = &remote.mine;
  fs::write(path.join("a.txt"), "first edit\n").unwrap();
  git(path, &["stash", "push", "-m", "!!app-stash<main>"]);
  let first = ws_git::stash_ids(path, "main").unwrap()[0].clone();
  fs::write(path.join("a.txt"), "second edit\n").unwrap();
  ws_git::stash_changes(path, "main").unwrap();
  let ids = ws_git::stash_ids(path, "main").unwrap();
  assert_eq!(ids.len(), 2);
  assert_eq!(ids[1], first);

  ws_git::stash_changes(path, "main").unwrap();
  assert_eq!(ws_git::stash_ids(path, "main").unwrap(), ids);

  fs::write(path.join("a.txt"), "terminal edit\n").unwrap();
  git(path, &["stash", "push", "-m", "terminal stash"]);
  let terminal_stash = git(path, &["rev-parse", "refs/stash"]);
  ws_git::restore_stash_by_id(path, "main", &first).unwrap();
  assert_eq!(fs::read_to_string(path.join("a.txt")).unwrap(), "first edit\n");
  assert_eq!(ws_git::stash_ids(path, "main").unwrap(), [ids[0].clone()]);
  assert_eq!(git(path, &["rev-parse", "refs/stash"]), terminal_stash);
  assert!(ws_git::discard_stash_by_id(path, "main", &first).is_err());
  assert_eq!(ws_git::stash_ids(path, "main").unwrap(), [ids[0].clone()]);
}

#[test]
fn a_pull_rebase_conflict_blocks_unrelated_writes_and_can_be_aborted() {
  let remote = Remote::new("operation-rebase");
  commit_file(&remote.mine, "a.txt", "local conflict\n", "local work");
  let old = git(&remote.mine, &["rev-parse", "HEAD"]);
  commit_file(&remote.other, "a.txt", "remote conflict\n", "remote work");
  ws_git::push(&remote.other, None, |_| {}).unwrap();
  git(&remote.mine, &["config", "pull.rebase", "true"]);

  assert!(ws_git::pull(&remote.mine, None, |_| {}).unwrap_err().contains("stopped during rebase"));
  assert_eq!(ws_git::summary(&remote.mine).unwrap().operation, ws_git::Operation::Rebase);
  assert!(ws_git::create_branch(&remote.mine, "blocked").unwrap_err().contains("Rebase in progress"));
  assert!(ws_git::discard_changes(&remote.mine, Path::new("a.txt")).unwrap_err().contains("Rebase in progress"));
  assert!(ws_git::resume_operation(&remote.mine, ws_git::Operation::Revert, ws_git::OperationStep::Abort).is_err());

  assert_eq!(ws_git::resume_operation(&remote.mine, ws_git::Operation::Rebase, ws_git::OperationStep::Abort).unwrap(), ws_git::Operation::Idle);
  assert_eq!(git(&remote.mine, &["rev-parse", "HEAD"]), old);
  assert_eq!(fs::read_to_string(remote.mine.join("a.txt")).unwrap(), "local conflict\n");

  assert!(ws_git::pull(&remote.mine, None, |_| {}).is_err());
  fs::write(remote.mine.join("a.txt"), "resolved\n").unwrap();
  git(&remote.mine, &["add", "--", "a.txt"]);
  assert_eq!(ws_git::resume_operation(&remote.mine, ws_git::Operation::Rebase, ws_git::OperationStep::Continue).unwrap(), ws_git::Operation::Idle);
  assert_eq!(git(&remote.mine, &["rev-parse", "HEAD^"]), git(&remote.other, &["rev-parse", "HEAD"]));
  assert_eq!(fs::read_to_string(remote.mine.join("a.txt")).unwrap(), "resolved\n");
}

/// Installs a `pre-push` hook in `mine` that prints `output` to the error stream and refuses the push.
fn refusing_pre_push_hook(dir: &Path, output: &str) {
  use std::os::unix::fs::PermissionsExt as _;
  let hook = dir.join(".git/hooks/pre-push");
  fs::create_dir_all(hook.parent().unwrap()).unwrap();
  fs::write(&hook, format!("#!/bin/sh\ncat >&2 <<'TEXT'\n{output}\nTEXT\nexit 1\n")).unwrap();
  fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
}

/// A Husky hook that fails with the findings of a type checker is reported with its name and exit code, and each finding on its own line.
#[test]
fn a_failing_husky_hook_is_reported_line_by_line_with_its_name() {
  let remote = Remote::new("husky-hook");
  commit_file(&remote.mine, "b.txt", "b", "more");
  refusing_pre_push_hook(
    &remote.mine,
    ".next/types/validator.ts(2190,39): error TS2307: Cannot find module '../app/page.js'\nFound 1 error in 1 file\nhusky - pre-push script failed (code 1)",
  );

  let message = ws_git::push(&remote.mine, None, |_| {}).unwrap_err();

  assert!(message.starts_with("The pre-push hook stopped this (exit code 1). It printed:\n"), "{message}");
  assert!(
    message.contains("\n.next/types/validator.ts(2190,39): error TS2307: Cannot find module '../app/page.js'\nFound 1 error in 1 file\n"),
    "{message}"
  );
  assert!(!message.contains("husky - "), "Husky's closing line is in the heading, not repeated: {message}");
  assert!(message.ends_with("Fix what it reports and try again; nothing was pushed."), "{message}");
}

/// A hook that does not say who it is keeps its words in separate lines too, under a plain heading.
#[test]
fn a_failing_plain_hook_keeps_its_lines() {
  let remote = Remote::new("plain-hook");
  commit_file(&remote.mine, "b.txt", "b", "more");
  refusing_pre_push_hook(&remote.mine, "lint: 2 problems\nsrc/a.rs:1 unused import");

  let message = ws_git::push(&remote.mine, None, |_| {}).unwrap_err();

  assert!(message.starts_with("A Git hook stopped this. It printed:\n"), "{message}");
  assert!(message.contains("lint: 2 problems\nsrc/a.rs:1 unused import\n"), "{message}");
}

/// A branch removed on the remote leaves with a fetch or a pull only when the default branch has its work.
#[test]
fn fetching_and_pulling_remove_only_merged_branches_deleted_on_the_remote() {
  for pull in [false, true] {
    let remote = Remote::new(if pull { "prune-pull" } else { "prune-fetch" });
    for branch in ["merged", "squashed", "abandoned", "unpushed", "open"] {
      git(&remote.mine, &["checkout", "-b", branch, "main"]);
      commit_file(&remote.mine, &format!("{branch}.txt"), branch, branch);
      git(&remote.mine, &["push", "-u", "origin", branch]);
    }
    git(&remote.mine, &["checkout", "unpushed"]);
    commit_file(&remote.mine, "later.txt", "later", "later");
    git(&remote.mine, &["checkout", "main"]);
    // The teammate merges one branch, squashes another and deletes both, along with two that were never merged.
    git(&remote.other, &["fetch"]);
    git(&remote.other, &["merge", "--no-ff", "--no-edit", "origin/merged"]);
    git(&remote.other, &["merge", "--squash", "origin/squashed"]);
    git(&remote.other, &["commit", "-m", "squash"]);
    git(&remote.other, &["push", "origin", "main"]);
    git(&remote.other, &["push", "origin", "--delete", "merged", "squashed", "abandoned", "unpushed"]);

    if pull {
      ws_git::pull(&remote.mine, None, |_| {}).unwrap();
    } else {
      ws_git::fetch(&remote.mine, None, |_| {}).unwrap();
    }

    assert_eq!(git(&remote.mine, &["branch", "--format=%(refname:short)"]), "abandoned\nmain\nopen\nunpushed");
    assert_eq!(git(&remote.mine, &["branch", "-r", "--format=%(refname:lstrip=3)"]), "HEAD\nmain\nopen");
    assert!(ws_git::branch_is_gone(&remote.mine, "merged"));
    assert!(!ws_git::branch_is_gone(&remote.mine, "abandoned"));
    // The kept branches say that their remote one is gone.
    let gone: Vec<String> = ws_git::branch_entries(&remote.mine).unwrap().into_iter().filter(|entry| entry.gone).map(|entry| entry.name).collect();
    assert_eq!(gone, ["abandoned", "unpushed"]);
  }
}
