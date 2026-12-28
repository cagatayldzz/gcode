//! A phone's changes to the entries of a folder stay inside it, never replace what is there and refuse an entry that changed
//! since it was planned.

use std::{fs, path::Path};
use ws_remote::{apply_change, folder, plan_change, ChangeError, FileChange, FOLDER_LIMIT};

/// Writes a file below a folder, making the folders on the way.
fn write(root: &Path, path: &str, content: &str) {
  let path = root.join(path);
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(path, content).unwrap();
}

/// Moves without replacing, as the application does.
fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
  assert!(to.symlink_metadata().is_err(), "a taken name reached the rename");
  fs::rename(from, to)
}

/// Stands for the Trash.
fn remove(path: &Path) -> std::io::Result<()> {
  if path.is_dir() {
    fs::remove_dir_all(path)
  } else {
    fs::remove_file(path)
  }
}

/// Applies a change with the revision of a plan made just now.
fn apply(root: &Path, change: &FileChange) -> Result<serde_json::Value, ChangeError> {
  let revision = plan_change(root, change)?["revision"].as_str().unwrap().to_string();
  apply_change(root, change, &revision, rename, remove)
}

/// A move change.
fn moved(path: &str, to: &str) -> FileChange {
  FileChange::Move { path: path.into(), to: to.into() }
}

/// Files and folders are made, renamed, moved and deleted.
#[test]
fn makes_moves_and_deletes() {
  let root = tempfile::tempdir().unwrap();
  apply(root.path(), &FileChange::Folder { path: "src".into() }).unwrap();
  apply(root.path(), &FileChange::File { path: "a.txt".into() }).unwrap();
  apply(root.path(), &moved("a.txt", "src/b.txt")).unwrap();
  assert!(root.path().join("src/b.txt").is_file());
  apply(root.path(), &FileChange::Delete { path: "src".into() }).unwrap();
  assert!(!root.path().join("src").exists());
}

/// A rename onto a taken name is previewed as a conflict with a free name, and changes neither file.
#[test]
fn previews_a_rename_collision() {
  let root = tempfile::tempdir().unwrap();
  write(root.path(), "one.txt", "one");
  write(root.path(), "two.txt", "two");
  write(root.path(), "two 2.txt", "also");
  let change = moved("one.txt", "two.txt");
  let plan = plan_change(root.path(), &change).unwrap();
  assert_eq!((plan["conflict"].as_str(), plan["suggestion"].as_str()), (Some("exists"), Some("two 3.txt")));
  assert!(matches!(apply(root.path(), &change), Err(ChangeError::Exists)));
  assert!(matches!(apply(root.path(), &FileChange::File { path: "two.txt".into() }), Err(ChangeError::Exists)));
  assert_eq!(fs::read_to_string(root.path().join("one.txt")).unwrap(), "one");
  assert_eq!(fs::read_to_string(root.path().join("two.txt")).unwrap(), "two");
}

/// An entry that changed after its plan is left alone, also when the change is deep inside a folder.
#[test]
fn refuses_a_changed_entry() {
  let root = tempfile::tempdir().unwrap();
  write(root.path(), "src/deep/a.txt", "a");
  let change = FileChange::Delete { path: "src".into() };
  let revision = plan_change(root.path(), &change).unwrap()["revision"].as_str().unwrap().to_string();
  write(root.path(), "src/deep/new.txt", "written after the plan");
  assert!(matches!(apply_change(root.path(), &change, &revision, rename, remove), Err(ChangeError::Changed)));
  assert!(root.path().join("src/deep/a.txt").is_file());
}

/// Nothing outside the folder or in Git's own data can be named.
#[test]
fn stays_inside_the_folder() {
  let outside = tempfile::tempdir().unwrap();
  write(outside.path(), "kept.txt", "kept");
  let root = tempfile::tempdir().unwrap();
  write(root.path(), ".git/config", "config");
  write(root.path(), "a.txt", "a");
  for path in ["../kept.txt", "/etc/hosts", ".git", ".git/config", ".GIT/config", ""] {
    assert!(matches!(plan_change(root.path(), &FileChange::Delete { path: path.into() }), Err(ChangeError::Missing)), "{path}");
  }
  assert!(plan_change(root.path(), &moved("a.txt", "../a.txt")).is_err());
  assert!(plan_change(root.path(), &moved("a.txt", ".git/a.txt")).is_err());
  #[cfg(unix)]
  {
    std::os::unix::fs::symlink(outside.path(), root.path().join("link")).unwrap();
    assert!(plan_change(root.path(), &FileChange::Delete { path: "link/kept.txt".into() }).is_err());
    // The link itself is what is deleted, not what it leads to.
    apply(root.path(), &FileChange::Delete { path: "link".into() }).unwrap();
  }
  assert!(outside.path().join("kept.txt").is_file());
}

/// A folder is not moved into itself.
#[test]
fn refuses_a_move_into_itself() {
  let root = tempfile::tempdir().unwrap();
  write(root.path(), "src/a.txt", "a");
  let change = moved("src", "src/inner");
  assert_eq!(plan_change(root.path(), &change).unwrap()["conflict"], "inside");
  assert!(matches!(apply(root.path(), &change), Err(ChangeError::Inside)));
}

/// A large tree is listed a folder at a time, cut with a mark, and counted up to a limit before it is deleted.
#[test]
fn bounds_a_large_tree() {
  let root = tempfile::tempdir().unwrap();
  for number in 0..FOLDER_LIMIT + 10 {
    write(root.path(), &format!("many/{number}.txt"), "x");
  }
  for number in 0..9_000 {
    write(root.path(), &format!("many/nested/{}/{number}.txt", number % 30), "x");
  }
  let listing = folder(root.path(), "many").unwrap();
  assert_eq!(listing["entries"].as_array().unwrap().len(), FOLDER_LIMIT);
  assert_eq!(listing["truncated"], true);
  let plan = plan_change(root.path(), &FileChange::Delete { path: "many".into() }).unwrap();
  assert_eq!((plan["entries"].as_u64(), plan["more"].as_bool()), (Some(10_000), Some(true)));
}
