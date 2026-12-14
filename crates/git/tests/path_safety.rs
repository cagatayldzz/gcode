//! Paths that would reach outside the repository are refused before anything is read or removed.

use std::{fs, path::Path, path::PathBuf, process::Command};

/// A repository with one commit, beside a file that is not part of it.
fn repository(root: &Path) -> PathBuf {
  let repository = root.join("repository");
  fs::create_dir(&repository).unwrap();
  let git = |args: &[&str]| assert!(Command::new("git").arg("-C").arg(&repository).args(args).output().unwrap().status.success(), "git {args:?}");
  git(&["init", "--initial-branch=main"]);
  git(&["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false", "commit", "--allow-empty", "-m", "base"]);
  fs::write(root.join("outside.txt"), "keep me").unwrap();
  repository
}

/// Discarding refuses `..` and absolute paths, and removes nothing.
#[test]
fn discard_refuses_paths_that_leave_the_repository() {
  let temp = tempfile::tempdir().unwrap();
  let repository = repository(temp.path());
  fs::write(repository.join("new.txt"), "new").unwrap();
  for path in [PathBuf::from("../outside.txt"), temp.path().join("outside.txt")] {
    assert!(ws_git::discard_many(&repository, &[PathBuf::from("new.txt"), path]).is_err());
  }
  assert!(repository.join("new.txt").exists());
  assert!(temp.path().join("outside.txt").exists());
}

/// A folder of the repository that is a symbolic link leads neither a removal nor a read outside.
#[cfg(unix)]
#[test]
fn a_symbolic_link_does_not_lead_outside_the_repository() {
  let temp = tempfile::tempdir().unwrap();
  let repository = repository(temp.path());
  std::os::unix::fs::symlink(temp.path(), repository.join("link")).unwrap();
  let through = PathBuf::from("link/outside.txt");
  let failed = ws_git::discard_many(&repository, std::slice::from_ref(&through)).unwrap();
  assert_eq!(failed.len(), 1);
  assert!(ws_git::file_versions(&repository, &through, 1024).is_err());
  assert_eq!(fs::read_to_string(temp.path().join("outside.txt")).unwrap(), "keep me");
  // The link itself is a new file and may be discarded; what it points at stays.
  ws_git::discard_changes(&repository, Path::new("link")).unwrap();
  assert!(!repository.join("link").exists());
  assert!(temp.path().join("outside.txt").exists());
}

/// A `.gitignore` that is a symbolic link is not written through.
#[cfg(unix)]
#[test]
fn ignoring_does_not_write_through_a_linked_gitignore() {
  let temp = tempfile::tempdir().unwrap();
  let repository = repository(temp.path());
  std::os::unix::fs::symlink(temp.path().join("outside.txt"), repository.join(".gitignore")).unwrap();
  assert!(ws_git::add_to_gitignore(&repository, &["*.log".into()]).is_err());
  assert_eq!(fs::read_to_string(temp.path().join("outside.txt")).unwrap(), "keep me");
}

/// Committing and staging refuse `..` and absolute paths, and leave the history as it was.
#[test]
fn commits_refuse_paths_that_leave_the_repository() {
  let temp = tempfile::tempdir().unwrap();
  let repository = repository(temp.path());
  let head = || git2::Repository::open(&repository).unwrap().head().unwrap().target().unwrap();
  let before = head();
  for path in [PathBuf::from("../outside.txt"), temp.path().join("outside.txt")] {
    assert!(ws_git::commit(&repository, std::slice::from_ref(&path), "message", "").is_err());
  }
  assert_eq!(head(), before);
}
