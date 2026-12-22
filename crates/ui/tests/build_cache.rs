//! Verifies that a new worktree is given the main checkout's compiled dependencies and nothing that belongs to one checkout.
#![cfg(target_os = "macos")]

use std::{fs, path::Path, process::Command};

/// Runs a program in `folder` and fails the test if it fails.
fn run(folder: &Path, program: &str, arguments: &[&str]) {
  let output = Command::new(program).args(arguments).current_dir(folder).output().unwrap();
  assert!(output.status.success(), "{program}: {}", String::from_utf8_lossy(&output.stderr));
}

/// Dependencies are copied; incremental state is not, and a build that already exists is left alone.
#[test]
fn a_new_worktree_gets_the_compiled_dependencies() {
  let temp = tempfile::tempdir().unwrap();
  let main = temp.path().join("main project");
  let linked = temp.path().join("linked project");
  fs::create_dir(&main).unwrap();
  run(&main, "git", &["init", "-q"]);
  run(
    &main,
    "git",
    &["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false", "commit", "-q", "--allow-empty", "-m", "base"],
  );
  run(&main, "git", &["worktree", "add", "-q", "--detach", linked.to_str().unwrap()]);
  for part in ["deps", "incremental"] {
    fs::create_dir_all(main.join("target/debug").join(part)).unwrap();
    fs::write(main.join("target/debug").join(part).join("file"), "built").unwrap();
  }
  let script = concat!(env!("CARGO_MANIFEST_DIR"), "/src/workspace/share_build_cache.sh");

  run(&linked, "bash", &[script]);
  assert_eq!(fs::read_to_string(linked.join("target/debug/deps/file")).unwrap(), "built");
  assert!(!linked.join("target/debug/incremental").exists());

  fs::write(linked.join("target/debug/deps/file"), "its own").unwrap();
  run(&linked, "bash", &[script]);
  assert_eq!(fs::read_to_string(linked.join("target/debug/deps/file")).unwrap(), "its own");
}
