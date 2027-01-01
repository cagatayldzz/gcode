//! How a push ends is told apart from what follows it, against a local bare remote whose hooks and programs stand in for the
//! network and the server.
#![cfg(unix)]

mod common;

use std::{
  fs,
  path::{Path, PathBuf},
  process::Command,
  time::{Duration, Instant},
};
use ws_git::{CancelToken, PushOutcome};

/// Runs Git for the test's own setup and checks, and returns what it printed.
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

/// A bare `origin` and a clone of it with one commit to push, in a temporary folder.
struct Remote {
  root: tempfile::TempDir,
  origin: PathBuf,
  mine: PathBuf,
}

impl Remote {
  /// Sets up both repositories and the commit.
  fn new() -> Self {
    let root = tempfile::tempdir().unwrap();
    let (origin, mine) = (root.path().join("origin.git"), root.path().join("mine"));
    git(root.path(), &["init", "--bare", "--initial-branch=main", "origin.git"]);
    // Hooks set for the whole machine must not replace the ones of a test.
    git(&origin, &["config", "core.hooksPath", origin.join("hooks").to_str().unwrap()]);
    git(root.path(), &["clone", origin.to_str().unwrap(), "mine"]);
    common::trust(&mine);
    git(&mine, &["config", "user.name", "Test"]);
    git(&mine, &["config", "user.email", "test@example.com"]);
    git(&mine, &["checkout", "-b", "main"]);
    commit(&mine, "a.txt", "one");
    git(&mine, &["push", "-u", "origin", "main"]);
    commit(&mine, "a.txt", "two");
    Self { origin, mine, root }
  }

  /// Copies the fixture `name` to `path` in the temporary folder, where it notes its runs beside itself.
  fn install(&self, name: &str, path: &Path) -> PathBuf {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    fs::copy(fixture, path).unwrap();
    path.to_path_buf()
  }

  /// Installs a fixture as a hook of the remote.
  fn hook(&self, hook: &str, name: &str) -> PathBuf {
    self.install(name, &self.origin.join("hooks").join(hook))
  }

  /// Makes `origin` run a fixture in place of the program that serves fetches or receives pushes.
  fn replace_program(&self, setting: &str, name: &str) -> PathBuf {
    let script = self.install(name, &self.root.path().join(name));
    git(&self.mine, &["config", setting, script.to_str().unwrap()]);
    script
  }

  /// The commit the remote has for `main`.
  fn remote_main(&self) -> String {
    git(&self.origin, &["rev-parse", "main"])
  }

  /// The commit the clone believes the remote has for `main`.
  fn tracked_main(&self) -> String {
    git(&self.mine, &["rev-parse", "origin/main"])
  }
}

/// Commits `text` as the content of `file`.
fn commit(dir: &Path, file: &str, text: &str) {
  fs::write(dir.join(file), text).unwrap();
  git(dir, &["add", "."]);
  git(dir, &["commit", "-m", text]);
}

/// How often a fixture ran.
fn runs(script: &Path) -> usize {
  fs::read_to_string(format!("{}.ran", script.display())).map_or(0, |text| text.lines().count())
}

/// Pushes the clone's checked-out branch without a connected account.
fn publish(remote: &Remote) -> PushOutcome {
  ws_git::publish(&remote.mine, None, |_| {})
}

#[test]
fn a_confirmed_push_needs_no_fetch_even_when_fetching_is_impossible() {
  let remote = Remote::new();
  let offline = remote.replace_program("remote.origin.uploadpack", "offline.sh");
  assert_eq!(publish(&remote), PushOutcome::Published { refresh: None });
  assert_eq!(runs(&offline), 0, "nothing is fetched");
  assert_eq!(remote.remote_main(), git(&remote.mine, &["rev-parse", "main"]));
  assert_eq!(remote.tracked_main(), remote.remote_main());
}

#[test]
fn a_branch_without_an_upstream_is_published() {
  let remote = Remote::new();
  git(&remote.mine, &["checkout", "-b", "topic"]);
  assert_eq!(publish(&remote), PushOutcome::Published { refresh: None });
  assert_eq!(git(&remote.origin, &["rev-parse", "topic"]), git(&remote.mine, &["rev-parse", "topic"]));
}

#[test]
fn a_push_that_is_not_a_fast_forward_fails_and_leaves_the_remote_alone() {
  let remote = Remote::new();
  git(remote.root.path(), &["clone", remote.origin.to_str().unwrap(), "other"]);
  let other = remote.root.path().join("other");
  commit(&other, "b.txt", "theirs");
  git(&other, &["push"]);
  let theirs = remote.remote_main();
  let PushOutcome::Failed(message) = publish(&remote) else { panic!("a refused push is a failure") };
  assert!(message.contains("fetch first"), "{message}");
  assert_eq!(remote.remote_main(), theirs);
}

#[test]
fn a_refused_login_is_a_failure() {
  let remote = Remote::new();
  let refused = remote.replace_program("remote.origin.receivepack", "refuse_login.sh");
  let before = remote.remote_main();
  let PushOutcome::Failed(message) = publish(&remote) else { panic!("a refused login is a failure") };
  assert!(message.contains("Authentication failed"), "{message}");
  assert_eq!(runs(&refused), 1);
  assert_eq!(remote.remote_main(), before);
}

#[test]
fn a_lost_answer_is_settled_by_asking_the_remote_and_the_branch_is_refreshed_after_a_switch() {
  let remote = Remote::new();
  let hook = remote.hook("reference-transaction", "lose_connection.sh");
  let pushed = git(&remote.mine, &["rev-parse", "main"]);
  let PushOutcome::Published { refresh: Some(destination) } = publish(&remote) else { panic!("the remote has the commit") };
  assert_eq!(runs(&hook), 1, "the push is not repeated");
  assert_eq!(remote.remote_main(), pushed);
  assert_ne!(remote.tracked_main(), pushed, "git was never told, so a refresh is due");
  // The refresh is for the pushed branch, whichever branch is checked out by then.
  git(&remote.mine, &["checkout", "-b", "elsewhere"]);
  ws_git::refresh_destination(&remote.mine, &destination, None).unwrap();
  assert_eq!(remote.tracked_main(), pushed);
}

#[test]
fn a_failed_refresh_leaves_the_push_as_it_was() {
  let remote = Remote::new();
  remote.hook("reference-transaction", "lose_connection.sh");
  let PushOutcome::Published { refresh: Some(destination) } = publish(&remote) else { panic!("the remote has the commit") };
  let before = remote.tracked_main();
  remote.replace_program("remote.origin.uploadpack", "offline.sh");
  let error = ws_git::refresh_destination(&remote.mine, &destination, None).unwrap_err();
  assert!(error.contains("unable to reach"), "{error}");
  assert_eq!(remote.tracked_main(), before);
  assert_eq!(remote.remote_main(), git(&remote.mine, &["rev-parse", "main"]));
}

#[test]
fn a_connection_lost_before_the_branch_moved_is_unknown() {
  let remote = Remote::new();
  let hook = remote.hook("pre-receive", "lose_connection.sh");
  let before = remote.remote_main();
  let outcome = publish(&remote);
  assert!(matches!(outcome, PushOutcome::Unknown(_)), "{outcome:?}");
  assert_eq!(runs(&hook), 1, "the push is not repeated");
  assert_eq!(remote.remote_main(), before);
}

#[test]
fn a_lost_answer_from_a_remote_that_cannot_be_asked_is_unknown() {
  let remote = Remote::new();
  let hook = remote.hook("reference-transaction", "lose_connection.sh");
  remote.replace_program("remote.origin.uploadpack", "offline.sh");
  let outcome = publish(&remote);
  assert!(matches!(outcome, PushOutcome::Unknown(_)), "{outcome:?}");
  assert_eq!(runs(&hook), 1, "the push is not repeated");
}

#[test]
fn a_stopped_push_is_told_as_stopped() {
  let remote = Remote::new();
  let hook = remote.hook("pre-receive", "slow_hook.sh");
  let token = CancelToken::default();
  let stop = std::thread::spawn({
    let (token, hook) = (token.clone(), hook.clone());
    move || {
      // Stop only once the remote is at work on the push.
      let started = Instant::now();
      while runs(&hook) == 0 && started.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(20));
      }
      token.cancel();
    }
  });
  assert_eq!(ws_git::with_cancel(&token, || publish(&remote)), PushOutcome::Stopped);
  stop.join().unwrap();
  assert_eq!(runs(&hook), 1);
}

#[test]
fn a_branch_pushed_by_name_tells_a_lost_answer_apart_from_a_refusal() {
  let remote = Remote::new();
  remote.hook("pre-receive", "lose_connection.sh");
  let outcome = ws_git::publish_branch(&remote.mine, "main", None, |_| {});
  assert!(matches!(outcome, PushOutcome::Unknown(_)), "{outcome:?}");
  let error = outcome.settled(&remote.mine, None).unwrap_err();
  assert!(error.starts_with(ws_git::UNCONFIRMED), "{error}");
}

#[test]
fn a_branch_the_remote_took_is_settled_and_tracked_although_the_answer_was_lost() {
  let remote = Remote::new();
  let hook = remote.hook("reference-transaction", "lose_connection.sh");
  ws_git::publish_branch(&remote.mine, "main", None, |_| {}).settled(&remote.mine, None).unwrap();
  assert_eq!(runs(&hook), 1, "the push is not repeated");
  assert_eq!(remote.tracked_main(), git(&remote.mine, &["rev-parse", "main"]));
}

#[test]
fn where_a_push_goes_is_read_before_it() {
  let remote = Remote::new();
  let place = ws_git::push_place(&remote.mine);
  assert_eq!((place.remote.as_str(), place.upstream), ("origin", true));
  git(&remote.mine, &["checkout", "-b", "topic"]);
  assert!(!ws_git::push_place(&remote.mine).upstream);
}
