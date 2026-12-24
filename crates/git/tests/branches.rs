//! Exercises branch creation, switching, branch-specific stashes, and file history in temporary repositories.

mod common;

use std::{fs, path::PathBuf};
use ws_git::{branches, create_branch, diff_files, summary, switch_branch};

fn repository(name: &str) -> PathBuf {
  let dir = std::env::temp_dir().join(format!("ws-git-branches-{name}-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  let repository = git2::Repository::init_opts(&dir, git2::RepositoryInitOptions::new().initial_head("main").unwrap()).unwrap();
  let mut config = repository.config().unwrap();
  config.set_str("user.name", "Test").unwrap();
  config.set_str("user.email", "test@example.com").unwrap();
  common::trust(&dir);
  dir
}

fn commit_all(dir: &std::path::Path, message: &str) {
  let repository = git2::Repository::open(dir).unwrap();
  let mut index = repository.index().unwrap();
  index.add_all(["*"], git2::IndexAddOption::DEFAULT, None).unwrap();
  index.write().unwrap();
  let tree = repository.find_tree(index.write_tree().unwrap()).unwrap();
  let signature = repository.signature().unwrap();
  let parent = repository.head().ok().and_then(|head| head.peel_to_commit().ok());
  repository.commit(Some("HEAD"), &signature, &signature, message, &tree, &parent.iter().collect::<Vec<_>>()).unwrap();
}

#[test]
fn the_file_timeline_tracks_only_the_selected_literal_path() {
  let dir = repository("file-history");
  let target = dir.join("notes[1].md");
  let other = dir.join("notes1.md");
  assert!(ws_git::file_history(&target, 10).unwrap().is_empty());
  fs::write(&target, "first version").unwrap();
  fs::write(&other, "other file").unwrap();
  commit_all(&dir, "initial");
  fs::write(&other, "unrelated change").unwrap();
  commit_all(&dir, "unrelated");
  fs::write(&target, "second version").unwrap();
  commit_all(&dir, "edit selected file");

  let history = ws_git::file_history(&target, 10).unwrap();
  let mut summaries: Vec<_> = history.iter().map(|commit| commit.summary.as_str()).collect();
  summaries.sort_unstable();
  assert_eq!(summaries, ["edit selected file", "initial"]);
  assert_eq!(ws_git::file_history(&target, 1).unwrap().len(), 1);
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_new_branch_is_created_and_checked_out() {
  let dir = repository("create");
  fs::write(dir.join("a.txt"), "a").unwrap();
  commit_all(&dir, "first");
  create_branch(&dir, "feature/search").unwrap();
  assert_eq!(summary(&dir).unwrap().branch, "feature/search");
  assert_eq!(branches(&dir).unwrap(), vec!["feature/search", "main"]);
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn bad_and_duplicate_branch_names_are_refused() {
  let dir = repository("names");
  fs::write(dir.join("a.txt"), "a").unwrap();
  commit_all(&dir, "first");
  assert!(create_branch(&dir, "  ").is_err());
  assert!(create_branch(&dir, "has space").is_err());
  assert!(create_branch(&dir, "main").unwrap_err().contains("already exists"));
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_branch_in_a_repository_without_commits_renames_the_unborn_one() {
  let dir = repository("unborn");
  create_branch(&dir, "develop").unwrap();
  assert_eq!(summary(&dir).unwrap().branch, "develop");
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn switching_moves_the_files_and_keeps_uncommitted_work() {
  let dir = repository("switch");
  fs::write(dir.join("a.txt"), "main").unwrap();
  commit_all(&dir, "first");
  create_branch(&dir, "other").unwrap();
  fs::write(dir.join("b.txt"), "only on other").unwrap();
  commit_all(&dir, "second");
  switch_branch(&dir, "main").unwrap();
  assert!(!dir.join("b.txt").exists());
  fs::write(dir.join("a.txt"), "edited").unwrap();
  switch_branch(&dir, "other").unwrap();
  assert!(dir.join("b.txt").exists());
  assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "edited");
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_switch_that_would_overwrite_changes_is_refused_and_loses_nothing() {
  let dir = repository("conflict");
  fs::write(dir.join("a.txt"), "one").unwrap();
  commit_all(&dir, "first");
  create_branch(&dir, "other").unwrap();
  fs::write(dir.join("a.txt"), "two").unwrap();
  commit_all(&dir, "second");
  switch_branch(&dir, "main").unwrap();
  fs::write(dir.join("a.txt"), "unsaved").unwrap();
  let error = switch_branch(&dir, "other").unwrap_err();
  assert!(error.contains("overwritten"), "{error}");
  assert_eq!(summary(&dir).unwrap().branch, "main");
  assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "unsaved");
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn switching_to_a_missing_branch_fails() {
  let dir = repository("missing");
  fs::write(dir.join("a.txt"), "a").unwrap();
  commit_all(&dir, "first");
  assert!(switch_branch(&dir, "nope").unwrap_err().contains("no branch"));
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_diff_of_several_files_names_each_of_them() {
  let dir = repository("diff");
  fs::write(dir.join("a.txt"), "a\n").unwrap();
  commit_all(&dir, "first");
  fs::write(dir.join("a.txt"), "changed\n").unwrap();
  fs::write(dir.join("new.txt"), "fresh\n").unwrap();
  let diff = diff_files(&dir, &[PathBuf::from("a.txt"), PathBuf::from("new.txt")]).unwrap();
  assert!(diff.contains("diff --git a/a.txt b/a.txt") && diff.contains("+changed"));
  assert!(diff.contains("diff --git a/new.txt b/new.txt") && diff.contains("+fresh"));
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn pushing_publishes_a_branch_that_has_no_upstream_yet() {
  let remote = std::env::temp_dir().join(format!("ws-git-branches-remote-{}", std::process::id()));
  let _ = fs::remove_dir_all(&remote);
  git2::Repository::init_bare(&remote).unwrap();
  let dir = repository("push");
  fs::write(dir.join("a.txt"), "a").unwrap();
  commit_all(&dir, "first");
  git2::Repository::open(&dir).unwrap().remote("origin", remote.to_str().unwrap()).unwrap();
  ws_git::push(&dir, None, |_| {}).unwrap();
  assert!(git2::Repository::open_bare(&remote).unwrap().find_reference("refs/heads/main").is_ok());
  fs::write(dir.join("b.txt"), "b").unwrap();
  commit_all(&dir, "second");
  ws_git::push(&dir, None, |_| {}).unwrap();
  fs::remove_dir_all(dir).unwrap();
  fs::remove_dir_all(remote).unwrap();
}

#[test]
fn pushing_without_a_remote_reports_git_s_message() {
  let dir = repository("noremote");
  fs::write(dir.join("a.txt"), "a").unwrap();
  commit_all(&dir, "first");
  assert!(!ws_git::push(&dir, None, |_| {}).unwrap_err().is_empty());
  fs::remove_dir_all(dir).unwrap();
}

fn remote_pair(name: &str) -> (PathBuf, PathBuf) {
  let remote = std::env::temp_dir().join(format!("ws-git-sync-{name}-remote-{}", std::process::id()));
  let _ = fs::remove_dir_all(&remote);
  git2::Repository::init_opts(&remote, git2::RepositoryInitOptions::new().bare(true).initial_head("main").unwrap()).unwrap();
  let dir = repository(&format!("sync-{name}"));
  fs::write(dir.join("a.txt"), "a").unwrap();
  commit_all(&dir, "first");
  git2::Repository::open(&dir).unwrap().remote("origin", remote.to_str().unwrap()).unwrap();
  (dir, remote)
}

#[test]
fn a_repository_without_a_remote_has_no_sync_status() {
  let dir = repository("nosync");
  fs::write(dir.join("a.txt"), "a").unwrap();
  commit_all(&dir, "first");
  assert_eq!(summary(&dir).unwrap().sync, None);
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_repository_without_commits_has_nothing_to_publish() {
  let dir = repository("unborn-sync");
  git2::Repository::open(&dir).unwrap().remote("origin", "https://example.com/x.git").unwrap();
  fs::write(dir.join("a.txt"), "a").unwrap();
  let before = summary(&dir).unwrap();
  assert!(!before.sync.as_ref().unwrap().has_commits);
  assert!(!before.status().1);
  commit_all(&dir, "first");
  let after = summary(&dir).unwrap();
  assert!(after.sync.as_ref().unwrap().has_commits);
  assert!(after.status().1);
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_branch_not_yet_pushed_has_no_upstream_and_then_counts_commits_ahead() {
  let (dir, remote) = remote_pair("ahead");
  let before = summary(&dir).unwrap().sync.unwrap();
  assert_eq!((before.remote.as_str(), before.upstream, before.ahead, before.behind), ("origin", false, 0, 0));
  ws_git::push(&dir, None, |_| {}).unwrap();
  let pushed = summary(&dir).unwrap().sync.unwrap();
  assert!(pushed.upstream && pushed.ahead == 0);
  fs::write(dir.join("b.txt"), "b").unwrap();
  commit_all(&dir, "second");
  assert_eq!(summary(&dir).unwrap().sync.unwrap().ahead, 1);
  fs::remove_dir_all(dir).unwrap();
  fs::remove_dir_all(remote).unwrap();
}

#[test]
fn fetching_shows_new_remote_commits_as_behind_and_pulling_catches_up() {
  let (dir, remote) = remote_pair("behind");
  ws_git::push(&dir, None, |_| {}).unwrap();
  // Another clone pushes a commit.
  let parent = std::env::temp_dir().join(format!("ws-git-sync-parent2-{}", std::process::id()));
  let _ = fs::remove_dir_all(&parent);
  fs::create_dir_all(&parent).unwrap();
  let second = ws_git::clone(remote.to_str().unwrap(), &parent, None).unwrap();
  let repository = git2::Repository::open(&second).unwrap();
  let mut config = repository.config().unwrap();
  config.set_str("user.name", "Test").unwrap();
  config.set_str("user.email", "test@example.com").unwrap();
  fs::write(second.join("c.txt"), "c").unwrap();
  commit_all(&second, "from elsewhere");
  ws_git::push(&second, None, |_| {}).unwrap();

  assert_eq!(summary(&dir).unwrap().sync.unwrap().behind, 0);
  ws_git::fetch(&dir, None, |_| {}).unwrap();
  let fetched = summary(&dir).unwrap().sync.unwrap();
  assert_eq!(fetched.behind, 1);
  assert!(fetched.last_fetched.is_some());
  ws_git::pull(&dir, None, |_| {}).unwrap();
  assert_eq!(summary(&dir).unwrap().sync.unwrap().behind, 0);
  assert!(dir.join("c.txt").exists());
  for path in [dir, remote, parent] {
    fs::remove_dir_all(path).unwrap();
  }
}

/// A release tag fetched onto an existing commit invalidates History even when both branch tips stay put.
#[test]
fn fetching_a_release_tag_invalidates_history_without_moving_the_branch() {
  let (dir, remote) = remote_pair("release-tag");
  ws_git::push(&dir, None, |_| {}).unwrap();
  let stamp = ws_git::history_stamp(&dir).unwrap();
  let commit = ws_git::head_id(&dir).unwrap();
  ws_git::create_tag(&remote, &commit, "v0.76.0").unwrap();

  assert_eq!(ws_git::history_stamp(&dir).unwrap(), stamp);
  ws_git::fetch(&dir, None, |_| {}).unwrap();

  let sync = summary(&dir).unwrap().sync.unwrap();
  assert_eq!((sync.ahead, sync.behind), (0, 0));
  assert_ne!(ws_git::history_stamp(&dir).unwrap(), stamp);
  assert_eq!(ws_git::history(&dir, 1).unwrap()[0].tags, ["v0.76.0"]);
  fs::remove_dir_all(dir).unwrap();
  fs::remove_dir_all(remote).unwrap();
}

#[test]
fn a_change_of_another_branch_invalidates_history() {
  let (dir, remote) = remote_pair("other-branch");
  let stamp = ws_git::history_stamp(&dir).unwrap();
  let repository = git2::Repository::open(&dir).unwrap();
  let head = repository.head().unwrap().peel_to_commit().unwrap();
  // A branch made and then moved elsewhere, while the checked-out one stays where it is.
  repository.branch("side", &head, false).unwrap();
  let made = ws_git::history_stamp(&dir).unwrap();
  assert_ne!(made, stamp);
  let author = git2::Signature::now("Ada", "ada@example.com").unwrap();
  repository.commit(Some("refs/heads/side"), &author, &author, "side", &head.tree().unwrap(), &[&head]).unwrap();
  assert_ne!(ws_git::history_stamp(&dir).unwrap(), made);
  fs::remove_dir_all(dir).unwrap();
  fs::remove_dir_all(remote).unwrap();
}

#[test]
fn a_push_reports_git_s_progress_while_it_runs() {
  let (dir, remote) = remote_pair("progress");
  let mut lines = Vec::new();
  ws_git::push(&dir, None, |line| lines.push(line.to_string())).unwrap();
  assert!(!lines.is_empty(), "no progress was reported");
  assert!(lines.iter().all(|line| !line.contains('\r') && !line.is_empty()));
  fs::remove_dir_all(dir).unwrap();
  fs::remove_dir_all(remote).unwrap();
}

#[test]
fn the_remote_url_and_the_last_commit_summary_are_read() {
  let (dir, remote) = remote_pair("url");
  assert_eq!(ws_git::remote_url(&dir).as_deref(), remote.to_str());
  assert_eq!(ws_git::head_summary(&dir).as_deref(), Some("first"));
  let plain = repository("nourl");
  assert_eq!(ws_git::remote_url(&plain), None);
  fs::remove_dir_all(dir).unwrap();
  fs::remove_dir_all(remote).unwrap();
  fs::remove_dir_all(plain).unwrap();
}

#[test]
fn credentials_reach_git_through_the_helper_and_stay_out_of_debug_output() {
  let credentials = ws_git::Credentials::for_url("https://example.com/a.git", "user".into(), "s3cret".into()).unwrap();
  assert!(!format!("{credentials:?}").contains("s3cret"));
  // A local remote needs no login, so a push with credentials must simply work: the helper is only asked when a server wants it.
  let (dir, remote) = remote_pair("credentials");
  ws_git::push(&dir, Some(&credentials), |_| {}).unwrap();
  assert!(git2::Repository::open_bare(&remote).unwrap().find_reference("refs/heads/main").is_ok());
  // Git itself asks the helper: `git credential fill` for a host answers with the user name and password.
  let mut child = std::process::Command::new("git")
    .args(["-c", "credential.helper=", "-c"])
    .arg(format!("credential.helper={}", ws_git::CREDENTIAL_HELPER))
    .args(["credential", "fill"])
    .env("WS_GIT_USERNAME", "user")
    .env("WS_GIT_PASSWORD", "s3cret")
    .env("GIT_TERMINAL_PROMPT", "0")
    .stdin(std::process::Stdio::piped())
    .stdout(std::process::Stdio::piped())
    .spawn()
    .unwrap();
  std::io::Write::write_all(&mut child.stdin.take().unwrap(), b"protocol=https\nhost=example.com\n\n").unwrap();
  let output = child.wait_with_output().unwrap();
  let answer = String::from_utf8_lossy(&output.stdout);
  assert!(answer.contains("username=user") && answer.contains("password=s3cret"), "{answer}");
  fs::remove_dir_all(dir).unwrap();
  fs::remove_dir_all(remote).unwrap();
}

/// A server that answers every request with 403 and counts them.
fn refusing_server() -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
  use std::io::{Read, Write};
  let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
  let url = format!("http://{}/owner/repo.git", listener.local_addr().unwrap());
  let seen = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
  let counter = seen.clone();
  std::thread::spawn(move || {
    for stream in listener.incoming() {
      let Ok(mut stream) = stream else { break };
      let mut buffer = [0u8; 4096];
      let _ = stream.read(&mut buffer);
      counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
      let _ = stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
  });
  (url, seen)
}

#[test]
fn a_refused_token_is_followed_by_the_users_own_login_and_the_message_says_both_failed() {
  let (url, seen) = refusing_server();
  let dir = repository("refused");
  fs::write(dir.join("a.txt"), "a").unwrap();
  commit_all(&dir, "first");
  git2::Repository::open(&dir).unwrap().remote("origin", &url).unwrap();
  let credentials = ws_git::Credentials::for_url(&url, "me".into(), "tok".into()).unwrap();

  let error = ws_git::push(&dir, Some(&credentials), |_| {}).unwrap_err();
  assert!(error.contains("403") && error.contains("refused the token of the connected account") && error.contains("own Git login"), "{error}");
  assert_eq!(seen.load(std::sync::atomic::Ordering::SeqCst), 2, "the token was tried, then the user's own login");

  // Without a connected account there is only one attempt and the plain message.
  let error = ws_git::push(&dir, None, |_| {}).unwrap_err();
  assert!(error.contains("403") && !error.contains("connected account"), "{error}");
  assert!(error.contains("no login to give Git") && error.contains("Settings → Git accounts"), "the message says what to do: {error}");
  assert_eq!(seen.load(std::sync::atomic::Ordering::SeqCst), 3);
  fs::remove_dir_all(dir).unwrap();
}

/// A bare remote whose pre-receive hook says `output` and refuses the push, the way a host refuses a commit.
fn refusing_remote(name: &str, output: &str) -> PathBuf {
  let remote = std::env::temp_dir().join(format!("ws-git-hook-{name}-{}", std::process::id()));
  let _ = fs::remove_dir_all(&remote);
  git2::Repository::init_opts(&remote, git2::RepositoryInitOptions::new().bare(true).initial_head("main").unwrap()).unwrap();
  let hook = remote.join("hooks/pre-receive");
  fs::create_dir_all(remote.join("hooks")).unwrap();
  // The hook's first lines are progress reports, like a host's: they must not end up in the message.
  fs::write(
    &hook,
    format!("#!/bin/sh\necho 'Resolving deltas:  43% (20/46)' >&2\necho 'Resolving deltas:  45% (21/46)' >&2\necho '{output}' >&2\nexit 1\n"),
  )
  .unwrap();
  std::process::Command::new("chmod").arg("+x").arg(&hook).status().unwrap();
  remote
}

#[test]
fn a_rejected_push_gives_the_reason_not_git_s_last_line() {
  let remote = refusing_remote("reason", "protected branch: no pushes today");
  let dir = repository("reason");
  fs::write(dir.join("a.txt"), "a").unwrap();
  commit_all(&dir, "first");
  git2::Repository::open(&dir).unwrap().remote("origin", remote.to_str().unwrap()).unwrap();
  let error = ws_git::push(&dir, None, |_| {}).unwrap_err();
  assert!(error.contains("[remote rejected]") && error.contains("protected branch: no pushes today"), "{error}");
  assert!(!error.contains("failed to push some refs") && !error.contains("Resolving deltas"), "{error}");
  assert!(!error.contains(ws_git::WORKFLOWS_REFUSED));
  fs::remove_dir_all(dir).unwrap();
  fs::remove_dir_all(remote).unwrap();
}

#[test]
fn a_push_refused_for_workflow_files_says_which_permission_is_missing() {
  let remote = refusing_remote(
    "workflow",
    "refusing to allow a Personal Access Token to create or update workflow .github/workflows/ci.yml without workflow scope",
  );
  let dir = repository("workflow");
  fs::write(dir.join("a.txt"), "a").unwrap();
  commit_all(&dir, "first");
  git2::Repository::open(&dir).unwrap().remote("origin", remote.to_str().unwrap()).unwrap();
  let error = ws_git::push(&dir, None, |_| {}).unwrap_err();
  assert!(error.contains(ws_git::WORKFLOWS_REFUSED) && error.contains("`workflow` scope") && error.contains(".github/workflows"), "{error}");
  fs::remove_dir_all(dir).unwrap();
  fs::remove_dir_all(remote).unwrap();
}

#[test]
fn the_quick_status_counts_changes_and_says_whether_a_push_is_waiting() {
  assert_eq!(ws_git::quick_status(&std::env::temp_dir().join("ws-git-not-a-repository-folder")), None);
  let (dir, remote) = remote_pair("quick");
  assert_eq!(ws_git::quick_status(&dir), Some((0, true)), "an unpublished branch is waiting to be pushed");
  ws_git::push(&dir, None, |_| {}).unwrap();
  assert_eq!(ws_git::quick_status(&dir), Some((0, false)));
  fs::write(dir.join("b.txt"), "b").unwrap();
  assert_eq!(ws_git::quick_status(&dir), Some((1, false)), "a change is not a commit to push");
  commit_all(&dir, "second");
  assert_eq!(ws_git::quick_status(&dir), Some((0, true)));
  fs::remove_dir_all(dir).unwrap();
  fs::remove_dir_all(remote).unwrap();
}

#[test]
fn a_repository_without_a_remote_never_waits_for_a_push() {
  let dir = repository("quick-local");
  fs::write(dir.join("a.txt"), "a").unwrap();
  commit_all(&dir, "first");
  assert_eq!(ws_git::quick_status(&dir), Some((0, false)));
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn preview_versions_read_added_modified_and_deleted_files() {
  let dir = repository("preview-versions");
  let file = std::path::Path::new("preview.png");
  fs::write(dir.join(file), b"original").unwrap();

  let added = ws_git::file_versions(&dir, file, 16).unwrap();
  assert_eq!(added.original, None);
  assert_eq!(added.current.as_deref(), Some(b"original".as_slice()));

  commit_all(&dir, "Add preview");
  fs::write(dir.join(file), b"updated").unwrap();
  let modified = ws_git::file_versions(&dir, file, 16).unwrap();
  assert_eq!(modified.original.as_deref(), Some(b"original".as_slice()));
  assert_eq!(modified.current.as_deref(), Some(b"updated".as_slice()));
  assert!(ws_git::file_versions(&dir, file, 7).is_err());

  fs::remove_file(dir.join(file)).unwrap();
  let deleted = ws_git::file_versions(&dir, file, 16).unwrap();
  assert_eq!(deleted.original.as_deref(), Some(b"original".as_slice()));
  assert_eq!(deleted.current, None);
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_working_tree_patch_includes_staged_unstaged_and_untracked_files() {
  let dir = repository("working-tree-patch");
  fs::write(dir.join("staged.txt"), "original\n").unwrap();
  fs::write(dir.join("unstaged.txt"), "original\n").unwrap();
  commit_all(&dir, "Add tracked files");

  fs::write(dir.join("staged.txt"), "staged change\n").unwrap();
  let repository = git2::Repository::open(&dir).unwrap();
  let mut index = repository.index().unwrap();
  index.add_path(std::path::Path::new("staged.txt")).unwrap();
  index.write().unwrap();
  fs::remove_file(dir.join("unstaged.txt")).unwrap();
  fs::write(dir.join("untracked.txt"), "untracked change\n").unwrap();

  let patch = ws_git::all_changes_diff(&dir).unwrap();
  assert!(patch.contains("diff --git a/staged.txt b/staged.txt"));
  assert!(patch.contains("+staged change"));
  assert!(patch.contains("diff --git a/unstaged.txt b/unstaged.txt"));
  assert!(patch.contains("+++ /dev/null"));
  assert!(patch.contains("diff --git a/untracked.txt b/untracked.txt"));
  assert!(patch.contains("+untracked change"));
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_diff_of_many_files_matches_bracketed_paths_literally() {
  let dir = std::env::temp_dir().join(format!("ws-diff-literal-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(dir.join("app/[id]")).unwrap();
  git2::Repository::init(&dir).unwrap();
  fs::write(dir.join("app/[id]/page.tsx"), "page\n").unwrap();
  fs::write(dir.join("app/i/other.tsx"), "other\n").ok();
  let diff = diff_files(&dir, &[PathBuf::from("app/[id]/page.tsx")]).unwrap();
  assert!(diff.contains("+page"));
  assert!(!diff.contains("other"));
  let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_new_branch_takes_the_changes_along_or_leaves_them_stashed() {
  let dir = repository("create-with-changes");
  fs::write(dir.join("a.txt"), "one\n").unwrap();
  commit_all(&dir, "initial");
  let current = |dir: &std::path::Path| git2::Repository::open(dir).unwrap().head().unwrap().shorthand().unwrap().to_string();

  fs::write(dir.join("a.txt"), "changed\n").unwrap();
  ws_git::create_branch_with(&dir, "brought", ws_git::Changes::Bring).unwrap();
  assert_eq!(current(&dir), "brought");
  assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "changed\n");
  commit_all(&dir, "brought");

  fs::write(dir.join("a.txt"), "more\n").unwrap();
  ws_git::create_branch_with(&dir, "clean", ws_git::Changes::Leave).unwrap();
  assert_eq!(current(&dir), "clean");
  assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "changed\n");
  assert!(ws_git::has_stash(&dir, "brought"));

  // A name that cannot be used stops before anything is stashed.
  fs::write(dir.join("a.txt"), "again\n").unwrap();
  assert!(ws_git::create_branch_with(&dir, "brought", ws_git::Changes::Leave).is_err());
  assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "again\n");
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn renamed_previews_read_the_original_path_and_binary_patches_track_edits() {
  let dir = tempfile::tempdir().unwrap();
  let repo = git2::Repository::init(dir.path()).unwrap();
  let mut config = repo.config().unwrap();
  config.set_str("user.name", "Test").unwrap();
  config.set_str("user.email", "test@example.com").unwrap();
  let original = std::path::Path::new("original.glb");
  let current = std::path::Path::new("current.glb");
  fs::write(dir.path().join(original), b"glTF\0first").unwrap();
  commit_all(dir.path(), "Add model");
  fs::rename(dir.path().join(original), dir.path().join(current)).unwrap();

  let versions = ws_git::file_versions_with_original(dir.path(), current, original, 16).unwrap();
  assert_eq!(versions.original.as_deref(), Some(b"glTF\0first".as_slice()));
  assert_eq!(versions.current, versions.original);

  let first_patch = ws_git::file_diff(dir.path(), current).unwrap();
  fs::write(dir.path().join(current), b"glTF\0other").unwrap();
  let second_patch = ws_git::file_diff(dir.path(), current).unwrap();
  assert_ne!(first_patch, second_patch);
}

#[test]
fn a_push_behind_the_remote_says_to_fetch_first_and_a_fetch_then_shows_the_commits() {
  let remote = std::env::temp_dir().join(format!("ws-git-fetch-first-remote-{}", std::process::id()));
  let _ = fs::remove_dir_all(&remote);
  git2::Repository::init_opts(&remote, git2::RepositoryInitOptions::new().bare(true).initial_head("main").unwrap()).unwrap();
  let (first, second) = (repository("fetch-first-a"), repository("fetch-first-b"));
  fs::write(first.join("a.txt"), "a").unwrap();
  commit_all(&first, "first");
  git2::Repository::open(&first).unwrap().remote("origin", remote.to_str().unwrap()).unwrap();
  ws_git::push(&first, None, |_| {}).unwrap();
  // A second clone of the remote pushes a commit the first one has not fetched.
  let run = |dir: &PathBuf, args: &[&str]| assert!(std::process::Command::new("git").current_dir(dir).args(args).status().unwrap().success());
  fs::remove_dir_all(&second).unwrap();
  assert!(std::process::Command::new("git").args(["clone", "-q", remote.to_str().unwrap(), second.to_str().unwrap()]).status().unwrap().success());
  run(&second, &["config", "user.email", "t@example.com"]);
  run(&second, &["config", "user.name", "T"]);
  fs::write(second.join("b.txt"), "b").unwrap();
  run(&second, &["add", "."]);
  run(&second, &["commit", "-q", "-m", "second"]);
  run(&second, &["push", "-q"]);
  // The first one commits too, and its push is turned down.
  fs::write(first.join("c.txt"), "c").unwrap();
  commit_all(&first, "third");
  let error = ws_git::push(&first, None, |_| {}).unwrap_err();
  assert!(error.contains(ws_git::FETCH_FIRST), "{error}");
  // Fetching shows the commit that was missing.
  ws_git::fetch(&first, None, |_| {}).unwrap();
  let sync = summary(&first).unwrap().sync.unwrap();
  assert_eq!((sync.ahead, sync.behind), (1, 1));
  for dir in [first, second, remote] {
    fs::remove_dir_all(dir).unwrap();
  }
}
