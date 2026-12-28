//! Checks tags, the reflog, commit subject rules, signing settings, hooks, and stopping a running `git` command.

mod common;

use std::{
  fs,
  path::Path,
  process::Command,
  time::{Duration, Instant},
};
use ws_git::{
  check_conventional, commit, create_annotated_tag, create_tag, delete_tag, hooks, reflog, set_signing, signing, tags, with_cancel, CancelToken,
  Signing, SigningFormat, CANCELLED,
};

// Run Git in the disposable repository and fail the test when it fails.
fn git(path: &Path, arguments: &[&str]) -> String {
  let output = Command::new("git").arg("-C").arg(path).args(arguments).output().unwrap();
  assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8_lossy(&output.stdout).trim().to_string()
}

// A repository with one commit and settings that do not depend on the machine.
fn repository() -> tempfile::TempDir {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path();
  git(path, &["init", "-q", "-b", "main"]);
  for (key, value) in [("user.name", "Test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false"), ("tag.gpgsign", "false")] {
    git(path, &["config", key, value]);
  }
  git(path, &["config", "core.hooksPath", ".git/hooks"]);
  fs::write(path.join("a"), "1").unwrap();
  git(path, &["add", "."]);
  git(path, &["commit", "-q", "-m", "first"]);
  common::trust(path);
  dir
}

#[test]
fn tags_are_created_listed_and_deleted() {
  let dir = repository();
  let head = git(dir.path(), &["rev-parse", "HEAD"]);
  create_tag(dir.path(), &head, "light").unwrap();
  create_annotated_tag(dir.path(), &head, "release", "The release\n").unwrap();
  assert!(create_tag(dir.path(), &head, "light").unwrap_err().contains("already exists"));
  assert!(create_annotated_tag(dir.path(), &head, "empty", "  ").is_err());
  let listed = tags(dir.path()).unwrap();
  assert_eq!(listed.iter().map(|tag| tag.name.as_str()).collect::<Vec<_>>(), ["light", "release"]);
  assert!(listed.iter().all(|tag| tag.target == head));
  assert_eq!(listed[0].message, None);
  assert_eq!(listed[1].message.as_deref(), Some("The release"));
  delete_tag(dir.path(), "light").unwrap();
  assert_eq!(tags(dir.path()).unwrap().len(), 1);
  assert!(delete_tag(dir.path(), "light").is_err());
}

#[test]
fn the_reflog_shows_commits_a_reset_left_behind() {
  let dir = repository();
  fs::write(dir.path().join("a"), "2").unwrap();
  git(dir.path(), &["commit", "-qam", "second"]);
  let second = git(dir.path(), &["rev-parse", "HEAD"]);
  git(dir.path(), &["reset", "-q", "--hard", "HEAD~1"]);
  let entries = reflog(dir.path(), 100).unwrap();
  assert!(entries[0].message.starts_with("reset"), "{}", entries[0].message);
  assert_eq!(entries[0].lost, 0);
  let lost = entries.iter().find(|entry| entry.id == second).unwrap();
  assert_eq!(lost.lost, 1);
}

#[test]
fn a_detached_head_still_has_a_reflog() {
  let dir = repository();
  git(dir.path(), &["checkout", "-q", "--detach"]);
  assert!(!reflog(dir.path(), 100).unwrap().is_empty());
}

#[test]
fn conventional_subjects_are_recognized() {
  for good in ["feat: add it", "fix(ui)!: keep the cursor", "Merge branch 'main'", "Revert \"feat: add it\""] {
    assert_eq!(check_conventional(good), Ok(()), "{good}");
  }
  for bad in ["add it", "feature: add it", "fix(): x", "fix: ", "fix(ui: x"] {
    assert!(check_conventional(bad).is_err(), "{bad}");
  }
}

#[test]
fn signing_is_written_to_the_repository_and_read_back() {
  let dir = repository();
  let wanted = Signing { enabled: true, format: SigningFormat::Ssh, key: Some("/keys/id.pub".into()) };
  set_signing(dir.path(), &wanted).unwrap();
  assert_eq!(signing(dir.path()).unwrap(), wanted);
  set_signing(dir.path(), &Signing::default()).unwrap();
  assert!(!signing(dir.path()).unwrap().enabled);
}

#[test]
fn a_commit_that_cannot_be_signed_fails_and_changes_nothing() {
  let dir = repository();
  set_signing(dir.path(), &Signing { enabled: true, format: SigningFormat::Ssh, key: Some("/does/not/exist".into()) }).unwrap();
  fs::write(dir.path().join("a"), "2").unwrap();
  let head = git(dir.path(), &["rev-parse", "HEAD"]);
  assert!(commit(dir.path(), &["a".into()], "second", "").is_err());
  assert_eq!(git(dir.path(), &["rev-parse", "HEAD"]), head);
}

#[test]
fn hooks_are_listed_without_the_samples() {
  let dir = repository();
  let folder = dir.path().join(".git/hooks");
  fs::create_dir_all(&folder).unwrap();
  fs::write(folder.join("pre-commit"), "#!/bin/sh\n").unwrap();
  fs::write(folder.join("pre-push.sample"), "#!/bin/sh\n").unwrap();
  let found = hooks(dir.path()).unwrap();
  assert_eq!(found.iter().map(|hook| hook.name.as_str()).collect::<Vec<_>>(), ["pre-commit"]);
  #[cfg(unix)]
  assert!(!found[0].executable);
}

#[test]
fn a_cancelled_token_stops_a_command_before_and_while_it_runs() {
  let dir = repository();
  let token = CancelToken::default();
  token.cancel();
  let error = with_cancel(&token, || ws_git::fetch(dir.path(), None, |_| {})).unwrap_err();
  assert_eq!(error, CANCELLED);

  // A transport helper that never answers: only the cancellation ends the fetch.
  #[cfg(unix)]
  {
    git(dir.path(), &["remote", "add", "origin", "ext::sh -c sleep% 60"]);
    git(dir.path(), &["config", "protocol.ext.allow", "always"]);
    let token = CancelToken::default();
    let stop = token.clone();
    let asker = std::thread::spawn(move || {
      std::thread::sleep(Duration::from_millis(500));
      stop.cancel();
    });
    let started = Instant::now();
    let error = with_cancel(&token, || ws_git::fetch(dir.path(), None, |_| {})).unwrap_err();
    asker.join().unwrap();
    assert_eq!(error, CANCELLED);
    assert!(started.elapsed() < Duration::from_secs(20), "{:?}", started.elapsed());
  }
}

#[cfg(unix)]
#[test]
fn a_push_refused_by_a_protected_branch_says_why_and_keeps_the_commit() {
  use std::os::unix::fs::PermissionsExt as _;

  let dir = repository();
  let server = tempfile::tempdir().unwrap();
  git(server.path(), &["init", "--bare", "--initial-branch=main"]);
  git(dir.path(), &["remote", "add", "origin", server.path().to_str().unwrap()]);
  git(dir.path(), &["push", "-u", "origin", "HEAD"]);
  // The server's rule, as a protected branch would answer.
  let hook = server.path().join("hooks/pre-receive");
  std::fs::write(&hook, "#!/bin/sh\necho 'protected branch: changes need a pull request' >&2\nexit 1\n").unwrap();
  std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
  git(server.path(), &["config", "core.hooksPath", "hooks"]);
  git(dir.path(), &["commit", "--allow-empty", "-m", "local work"]);
  let head = git(dir.path(), &["rev-parse", "HEAD"]);
  let error = ws_git::push(dir.path(), None, |_| {}).unwrap_err();
  assert!(error.contains("protected branch"), "{error}");
  assert_eq!(git(dir.path(), &["rev-parse", "HEAD"]), head);
}

#[cfg(unix)]
#[test]
fn hooks_can_be_turned_off_and_health_problems_are_named() {
  let dir = repository();
  git(dir.path(), &["config", "core.hooksPath", ".hooks"]);
  std::fs::create_dir(dir.path().join(".hooks")).unwrap();
  std::fs::write(dir.path().join(".hooks/pre-commit"), "#!/bin/sh\nexit 0\n").unwrap();
  ws_git::set_hook_enabled(dir.path(), "pre-commit", true).unwrap();
  assert!(hooks(dir.path()).unwrap()[0].executable);
  ws_git::set_hook_enabled(dir.path(), "pre-commit", false).unwrap();
  assert!(!hooks(dir.path()).unwrap()[0].executable);
  assert!(ws_git::set_hook_enabled(dir.path(), "../config", true).is_err());

  let healthy = ws_git::repository_health(dir.path()).unwrap();
  assert!(healthy.iter().all(|finding| finding.healthy), "{healthy:?}");
  git(dir.path(), &["checkout", "--detach"]);
  assert!(ws_git::repository_health(dir.path()).unwrap().iter().any(|finding| !finding.healthy && finding.text.contains("detached")));
}
