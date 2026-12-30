//! Reviewed Git work against temporary repositories: a remote on disk, a clone that works in it, and what happens when what was
//! reviewed has changed.

use std::{fs, path::Path, process::Command};
use tempfile::TempDir;
use ws_git::{
  commit_reviewed, fetch_reviewed, pull_reviewed, push_reviewed, repository_state, reviewed_diff, stage_reviewed, without_logins, RefusalCode,
  StageSide,
};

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

/// A repository with one pushed commit, and the bare remote it pushed to.
fn repository() -> (TempDir, std::path::PathBuf) {
  let folder = tempfile::tempdir().unwrap();
  git(folder.path(), &["init", "--quiet", "--bare", "-b", "main", "remote.git"]);
  git(folder.path(), &["clone", "--quiet", "remote.git", "work"]);
  let work = folder.path().join("work");
  configure(&work);
  git(&work, &["symbolic-ref", "HEAD", "refs/heads/main"]);
  fs::write(work.join("file.txt"), lines(&[])).unwrap();
  git(&work, &["add", "file.txt"]);
  git(&work, &["commit", "--quiet", "-m", "Start"]);
  git(&work, &["push", "--quiet", "--set-upstream", "origin", "main"]);
  (folder, work)
}

/// An author and no signing, whatever the machine running the tests has set.
fn configure(work: &Path) {
  for (key, value) in [("user.name", "Tester"), ("user.email", "tester@example.com"), ("commit.gpgsign", "false")] {
    git(work, &["config", key, value]);
  }
}

/// One of two hunks is staged, committed and pushed; the other stays in the working tree.
#[test]
fn publishes_one_hunk_and_keeps_the_other() {
  let (folder, work) = repository();
  fs::write(work.join("file.txt"), lines(&[2, 18])).unwrap();
  let file = Path::new("file.txt");
  let diff = reviewed_diff(&work, file, StageSide::Unstaged).unwrap();
  assert!(diff.partial);
  assert_eq!(diff.patch.matches("\n@@ ").count(), 2);
  stage_reviewed(&work, file, StageSide::Unstaged, &diff.revision, &[0]).unwrap();

  let state = repository_state(&work, None).unwrap();
  assert_eq!((state.staged.len(), state.unstaged.len()), (1, 1));
  let done = commit_reviewed(&work, "Change the start", "", "main", &state.head, &state.index).unwrap();
  assert!(done.warning.is_none());

  let state = repository_state(&work, None).unwrap();
  let push = state.push.clone().unwrap();
  assert_eq!((push.remote.as_str(), push.branch.as_str(), push.ahead, push.new_branch), ("origin", "main", 1, false));
  assert_eq!(push.outgoing[0].summary, "Change the start");
  push_reviewed(&work, "main", &state.head, "origin", "main", None).unwrap();

  let remote = folder.path().join("remote.git");
  assert_eq!(git(&remote, &["show", "main:file.txt"]), lines(&[2]));
  assert_eq!(fs::read_to_string(work.join("file.txt")).unwrap(), lines(&[2, 18]));
  let left = reviewed_diff(&work, file, StageSide::Unstaged).unwrap();
  assert!(left.patch.contains("+changed 18") && !left.patch.contains("+changed 2\n"));
}

/// What changed after it was reviewed is not staged, unstaged, committed or pushed.
#[test]
fn refuses_what_changed_since_the_review() {
  let (_folder, work) = repository();
  let file = Path::new("file.txt");
  fs::write(work.join(file), lines(&[2])).unwrap();
  let diff = reviewed_diff(&work, file, StageSide::Unstaged).unwrap();
  fs::write(work.join(file), lines(&[3])).unwrap();
  let refused = stage_reviewed(&work, file, StageSide::Unstaged, &diff.revision, &[0]).unwrap_err();
  assert_eq!(refused.code, RefusalCode::Stale);
  assert!(repository_state(&work, None).unwrap().staged.is_empty());

  git(&work, &["add", "file.txt"]);
  let reviewed = repository_state(&work, None).unwrap();
  fs::write(work.join("other.txt"), "more\n").unwrap();
  git(&work, &["add", "other.txt"]);
  let refused = commit_reviewed(&work, "Stale", "", "main", &reviewed.head, &reviewed.index).unwrap_err();
  assert_eq!(refused.code, RefusalCode::Stale);

  let reviewed = repository_state(&work, None).unwrap();
  git(&work, &["commit", "--quiet", "-m", "Elsewhere"]);
  assert_eq!(commit_reviewed(&work, "Stale", "", "main", &reviewed.head, &reviewed.index).unwrap_err().code, RefusalCode::Stale);
  assert_eq!(push_reviewed(&work, "main", &reviewed.head, "origin", "main", None).unwrap_err().code, RefusalCode::Stale);
  assert_eq!(push_reviewed(&work, "other", &reviewed.head, "origin", "main", None).unwrap_err().code, RefusalCode::Stale);
}

/// A new file is moved as a whole, a changed binary one is told apart by its contents, and unstaging brings both back.
#[test]
fn moves_whole_files() {
  let (_folder, work) = repository();
  let file = Path::new("new.bin");
  fs::write(work.join(file), [0, 1, 2]).unwrap();
  let diff = reviewed_diff(&work, file, StageSide::Unstaged).unwrap();
  assert!(!diff.partial);
  fs::write(work.join(file), [0, 9, 9]).unwrap();
  assert_eq!(stage_reviewed(&work, file, StageSide::Unstaged, &diff.revision, &[]).unwrap_err().code, RefusalCode::Stale);
  let diff = reviewed_diff(&work, file, StageSide::Unstaged).unwrap();
  stage_reviewed(&work, file, StageSide::Unstaged, &diff.revision, &[]).unwrap();
  let staged = reviewed_diff(&work, file, StageSide::Staged).unwrap();
  stage_reviewed(&work, file, StageSide::Staged, &staged.revision, &[]).unwrap();
  assert!(repository_state(&work, None).unwrap().staged.is_empty());
}

/// A branch the remote moved past is not forced; after fetching, pulling over a clashing change stops on conflicts, which the
/// phone cannot stage away.
#[test]
fn recovers_from_a_remote_that_moved_on() {
  let (folder, work) = repository();
  git(folder.path(), &["clone", "--quiet", "remote.git", "other"]);
  let other = folder.path().join("other");
  configure(&other);
  fs::write(other.join("file.txt"), lines(&[5])).unwrap();
  git(&other, &["commit", "--quiet", "-am", "Theirs"]);
  git(&other, &["push", "--quiet"]);

  fs::write(work.join("file.txt"), lines(&[5, 6])).unwrap();
  git(&work, &["commit", "--quiet", "-am", "Ours"]);
  let head = repository_state(&work, None).unwrap().head;
  let refused = push_reviewed(&work, "main", &head, "origin", "main", None).unwrap_err();
  assert_eq!(refused.code, RefusalCode::FetchFirst, "{}", refused.message);

  fetch_reviewed(&work, "origin", None).unwrap();
  let pull = repository_state(&work, None).unwrap().pull.unwrap();
  assert_eq!((pull.ahead, pull.behind, pull.incoming[0].summary.as_str()), (1, 1, "Theirs"));
  let refused = pull_reviewed(&work, "main", &head, "origin", "main", None).unwrap_err();
  assert_eq!(refused.code, RefusalCode::Conflicts, "{}", refused.message);
  let state = repository_state(&work, None).unwrap();
  assert_eq!(state.conflicted, [Path::new("file.txt")]);
  assert_eq!(stage_reviewed(&work, Path::new("file.txt"), StageSide::Unstaged, "", &[]).unwrap_err().code, RefusalCode::Conflicts);
}

/// A branch without an upstream is previewed as new, pushed under its own name and follows it afterwards.
#[test]
fn publishes_a_new_branch() {
  let (_folder, work) = repository();
  git(&work, &["switch", "--quiet", "-c", "topic", "--track", "origin/main"]);
  git(&work, &["commit", "--quiet", "--allow-empty", "-m", "On a topic"]);
  let state = repository_state(&work, None).unwrap();
  let push = state.push.unwrap();
  // Following `main` does not make a push go there.
  assert_eq!((push.branch.as_str(), push.new_branch, push.ahead), ("topic", true, 1));
  git(&work, &["branch", "--unset-upstream"]);
  push_reviewed(&work, "topic", &state.head, "origin", "topic", None).unwrap();
  let pull = repository_state(&work, None).unwrap().pull.unwrap();
  assert_eq!((pull.branch.as_str(), pull.ahead, pull.behind), ("topic", 0, 0));
}

/// No login leaves the computer inside an address.
#[test]
fn hides_logins_in_addresses() {
  assert_eq!(without_logins("https://name:secret@host/a.git"), "https://host/a.git");
  assert_eq!(without_logins("fatal: 'https://token@host/' and git@host:a"), "fatal: 'https://host/' and git@host:a");
}
