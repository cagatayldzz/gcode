//! What a phone looks at stays inside the folder it was asked for, and says when something is cut or cannot be shown.

use std::{fs, path::Path, process::Command};
use ws_remote::{file, folder, git_state, BrowseError, FILE_LIMIT};

/// Writes a file below a folder, making the folders on the way.
fn write(root: &Path, path: &str, content: &[u8]) {
  let path = root.join(path);
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(path, content).unwrap();
}

/// Runs Git in a folder with an identity of its own.
fn git(root: &Path, arguments: &[&str]) {
  let identity = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"];
  assert!(Command::new("git").arg("-C").arg(root).args(identity).args(arguments).output().unwrap().status.success(), "{arguments:?}");
}

/// Folders come first and Git's own data is neither listed nor read.
#[test]
fn lists_folders_first_without_git_data() {
  let root = tempfile::tempdir().unwrap();
  write(root.path(), "b.txt", b"b");
  write(root.path(), "src/main.rs", b"fn main() {}");
  write(root.path(), ".git/config", b"secret");
  let listed = folder(root.path(), "").unwrap();
  assert_eq!(listed["entries"], serde_json::json!([{ "name": "src", "folder": true }, { "name": "b.txt", "folder": false }]));
  assert_eq!(file(root.path(), "src/main.rs").unwrap()["text"], "fn main() {}");
  assert_eq!(file(root.path(), ".git/config"), Err(BrowseError::Missing));
}

/// A path cannot leave the folder, neither by its spelling nor through a link.
#[test]
fn stays_inside_the_folder() {
  let outside = tempfile::tempdir().unwrap();
  write(outside.path(), "secret.txt", b"secret");
  let root = tempfile::tempdir().unwrap();
  let name = outside.path().file_name().unwrap().to_string_lossy().into_owned();
  assert_eq!(file(root.path(), &format!("../{name}/secret.txt")), Err(BrowseError::Missing));
  assert_eq!(file(root.path(), &outside.path().join("secret.txt").to_string_lossy()), Err(BrowseError::Missing));
  assert_eq!(folder(root.path(), ".."), Err(BrowseError::Missing));
  #[cfg(unix)]
  {
    std::os::unix::fs::symlink(outside.path(), root.path().join("link")).unwrap();
    assert_eq!(file(root.path(), "link/secret.txt"), Err(BrowseError::Missing));
    assert_eq!(folder(root.path(), "link"), Err(BrowseError::Missing));
  }
}

/// A long file is cut at a character and marked, and a binary one is refused.
#[test]
fn cuts_long_files_and_refuses_binary_ones() {
  let root = tempfile::tempdir().unwrap();
  write(root.path(), "long.txt", "é".repeat(FILE_LIMIT).as_bytes());
  write(root.path(), "odd.txt", format!("a{}", "é".repeat(FILE_LIMIT)).as_bytes());
  write(root.path(), "picture.bin", &[1, 0, 2]);
  for name in ["long.txt", "odd.txt"] {
    let read = file(root.path(), name).unwrap();
    assert_eq!(read["truncated"], true, "{name}");
    assert!(read["text"].as_str().unwrap().len() <= FILE_LIMIT, "{name}");
  }
  assert_eq!(file(root.path(), "picture.bin"), Err(BrowseError::Binary));
}

/// The changes below a folder of a repository are named from that folder.
#[test]
fn names_changes_from_the_folder() {
  let root = tempfile::tempdir().unwrap();
  assert_eq!(git_state(root.path()), Err(BrowseError::NoRepository));
  git(root.path(), &["init", "-b", "main"]);
  write(root.path(), "app/kept.txt", b"one\n");
  write(root.path(), "other.txt", b"one\n");
  git(root.path(), &["add", "."]);
  git(root.path(), &["commit", "-m", "start"]);
  write(root.path(), "app/kept.txt", b"one\ntwo\n");
  write(root.path(), "other.txt", b"two\n");
  let state = git_state(&root.path().join("app")).unwrap();
  assert_eq!(state["branch"], "main");
  assert_eq!(state["changes"], serde_json::json!([{ "path": "kept.txt", "kind": "M", "staged": false, "added": 1, "removed": 0 }]));
}
