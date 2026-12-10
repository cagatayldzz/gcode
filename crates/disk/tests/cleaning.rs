use std::{fs, path::Path};
use ws_disk::{clean, project_folders, scan};

/// Writes a file of `size` bytes, making its folders first.
fn file(path: &Path, size: usize) {
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(path, vec![7u8; size]).unwrap();
}

/// A repository with a Rust crate, a Node package in a subfolder, and a tracked folder that is only called `build`.
fn project(directory: &Path) -> std::path::PathBuf {
  let root = directory.join("app");
  git2::Repository::init(&root).unwrap();
  file(&root.join(".gitignore"), 0);
  fs::write(root.join(".gitignore"), "target/\nnode_modules/\n.wrangler/\n").unwrap();
  file(&root.join("Cargo.toml"), 10);
  file(&root.join("target/debug/big"), 200_000);
  file(&root.join("web/package.json"), 10);
  file(&root.join("web/node_modules/pkg/index.js"), 50_000);
  // Not ignored, so it is never offered even though a marker sits next to it.
  file(&root.join("web/build/keep.txt"), 10);
  // The local state of Cloudflare's wrangler is a cache; it needs no marker file, only to be ignored.
  file(&root.join("web/.wrangler/state/v3/data"), 30_000);
  root
}

/// Generated folders next to their marker and ignored by Git are found with their size; others are not.
#[test]
fn scan_finds_only_ignored_generated_folders() {
  let directory = tempfile::tempdir().unwrap();
  let root = project(directory.path());
  let usage = scan(&root);
  let found: Vec<_> = usage.artifacts.iter().map(|artifact| (artifact.kind, artifact.path.strip_prefix(&root).unwrap().to_owned())).collect();
  assert_eq!(found, vec![("Rust build", "target".into()), ("Node modules", "web/node_modules".into()), ("Wrangler cache", "web/.wrangler".into())]);
  assert!(usage.artifacts[0].bytes >= 200_000);
  assert!(usage.total >= usage.reclaimable());
}

/// Cleaning removes the generated folders and nothing else, and refuses a folder that is not one.
#[test]
fn clean_removes_generated_folders_and_refuses_others() {
  let directory = tempfile::tempdir().unwrap();
  let root = project(directory.path());
  let usage = scan(&root);
  let mut paths: Vec<_> = usage.artifacts.iter().map(|artifact| artifact.path.clone()).collect();
  paths.push(root.join("web/build"));
  paths.push(root.join("web"));
  let report = clean(&root, &paths);
  assert_eq!(report.removed, 3);
  assert_eq!(report.failed.len(), 2);
  assert!(report.freed >= 250_000);
  assert!(!root.join("target").exists());
  assert!(!root.join("web/node_modules").exists());
  assert!(!root.join("web/.wrangler").exists());
  assert!(root.join("web/build/keep.txt").exists());
  assert!(root.join("web/package.json").exists());
}

/// A project outside a Git repository offers nothing to clean, and its folders are listed without hidden ones.
#[test]
fn folders_without_git_offer_nothing_and_hidden_ones_are_not_projects() {
  let directory = tempfile::tempdir().unwrap();
  let root = directory.path().join("plain");
  file(&root.join("Cargo.toml"), 1);
  file(&root.join("target/x"), 1000);
  fs::create_dir_all(directory.path().join(".hidden")).unwrap();
  assert!(scan(&root).artifacts.is_empty());
  assert_eq!(project_folders(directory.path()), vec![root]);
}

/// An iOS project's `build` folder (Xcode DerivedData) is found next to an Xcode project or XcodeGen's `project.yml`, and only when
/// Git ignores it.
#[test]
fn xcode_build_folders_are_found_next_to_their_project() {
  let directory = tempfile::tempdir().unwrap();
  let root = directory.path().join("ios");
  git2::Repository::init(&root).unwrap();
  fs::write(root.join(".gitignore"), "/app/build/\n").unwrap();
  fs::create_dir_all(root.join("app/App.xcodeproj")).unwrap();
  file(&root.join("app/build/derived/Build/Products/app"), 40_000);
  file(&root.join("tools/project.yml"), 10);
  // Not ignored: kept out even though a marker sits next to it.
  file(&root.join("tools/build/keep.txt"), 10);
  let found: Vec<_> = scan(&root).artifacts.iter().map(|artifact| (artifact.kind, artifact.path.strip_prefix(&root).unwrap().to_owned())).collect();
  assert_eq!(found, vec![("Xcode build", "app/build".into())]);
}
