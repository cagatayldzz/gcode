//! Checks expansion, filename sorting, ignore markers, and filesystem actions in temporary directories.

use std::{collections::HashSet, fs};

// The included files ask the interface's language layer for their texts.
#[allow(unused_imports)]
mod strings {
  pub use ws_ui::strings::{tr, trf, trn};
}

// The test reaches only part of the file actions; the rest is for the interface.
#[allow(dead_code)]
#[path = "../src/explorer.rs"]
mod explorer;

#[test]
fn folders_come_first_and_only_expanded_folders_show_their_children() {
  let root = std::env::temp_dir().join(format!("ws-explorer-{}", std::process::id()));
  let _ = fs::remove_dir_all(&root);
  fs::create_dir_all(root.join("src")).unwrap();
  fs::create_dir_all(root.join(".git")).unwrap();
  fs::write(root.join("src/main.rs"), "").unwrap();
  fs::write(root.join("Cargo.toml"), "").unwrap();

  let collapsed: Vec<_> = explorer::rows(&root, &HashSet::new()).into_iter().map(|row| (row.name, row.depth)).collect();
  assert_eq!(collapsed, [("src".to_string(), 0), ("Cargo.toml".to_string(), 0)]);

  let expanded: HashSet<_> = [root.join("src")].into();
  let open: Vec<_> = explorer::rows(&root, &expanded).into_iter().map(|row| (row.name, row.depth)).collect();
  assert_eq!(open, [("src".to_string(), 0), ("main.rs".to_string(), 1), ("Cargo.toml".to_string(), 0)]);
  fs::remove_dir_all(root).unwrap();
}

#[test]
fn creating_an_entry_makes_subfolders_and_refuses_to_leave_or_replace() {
  let root = std::env::temp_dir().join(format!("ws-explorer-create-{}", std::process::id()));
  let _ = fs::remove_dir_all(&root);
  fs::create_dir_all(&root).unwrap();

  let file = explorer::create(&root, "src/lib.rs", false).unwrap();
  assert!(file.is_file());
  let folder = explorer::create(&root, "docs", true).unwrap();
  assert!(folder.is_dir());

  assert!(explorer::create(&root, "src/lib.rs", false).is_err());
  assert!(explorer::create(&root, "  ", false).is_err());
  assert!(explorer::create(&root, "../outside", false).is_err());
  assert!(explorer::create(&root, "/etc/outside", false).is_err());
  fs::remove_dir_all(root).unwrap();
}

#[test]
fn copying_and_moving_files_preserve_existing_destinations() {
  let root = tempfile::tempdir().unwrap();
  let source = root.path().join("notes.md");
  let existing = root.path().join("notes copy.md");
  let moved = root.path().join("renamed.md");
  fs::write(&source, "original").unwrap();
  fs::write(&existing, "existing").unwrap();
  let metadata = fs::symlink_metadata(&source).unwrap();

  assert!(explorer::move_file(&source, &existing).is_err());
  assert!(explorer::copy_file(&source, &existing, &metadata, false).is_err());
  assert_eq!(fs::read_to_string(&existing).unwrap(), "existing");

  let copy = explorer::copy_file(&source, &source, &metadata, true).unwrap();
  assert_eq!(copy, root.path().join("notes copy 2.md"));
  assert_eq!(fs::read_to_string(copy).unwrap(), "original");
  explorer::move_file(&source, &moved).unwrap();
  assert!(!source.exists());
  assert_eq!(fs::read_to_string(moved).unwrap(), "original");
}

#[test]
fn entries_ignored_by_git_are_marked_and_their_children_inherit_it() {
  let root = tempfile::tempdir().unwrap();
  git2::Repository::init(root.path()).unwrap();
  fs::create_dir_all(root.path().join("target/debug")).unwrap();
  fs::create_dir_all(root.path().join("src")).unwrap();
  fs::write(root.path().join(".gitignore"), "/target/\n").unwrap();
  fs::write(root.path().join("src/main.rs"), "").unwrap();

  let expanded: HashSet<_> = [root.path().join("target"), root.path().join("src")].into();
  let rows: Vec<_> = explorer::rows(root.path(), &expanded).into_iter().map(|row| (row.name, row.ignored)).collect();
  assert_eq!(
    rows,
    [
      ("src".to_string(), false),
      ("main.rs".to_string(), false),
      ("target".to_string(), true),
      ("debug".to_string(), true),
      (".gitignore".to_string(), false)
    ]
  );
}

#[test]
fn names_are_sorted_byte_by_byte_as_git_lists_them() {
  let root = tempfile::tempdir().unwrap();
  for folder in ["scripts", ".cargo", "apps", "Docs", "HexumiTests", "changelog", "build", "Hexumi"] {
    fs::create_dir(root.path().join(folder)).unwrap();
  }
  for file in ["README.md", "package.json", "project.yml", "AGENTS.md", ".gitignore", "v10.md", "v2.md", "v02.md"] {
    fs::write(root.path().join(file), "").unwrap();
  }
  let names: Vec<_> = explorer::rows(root.path(), &HashSet::new()).into_iter().map(|row| row.name).collect();
  assert_eq!(
    names,
    [
      ".cargo",
      "Docs",
      "Hexumi",
      "HexumiTests",
      "apps",
      "build",
      "changelog",
      "scripts",
      ".gitignore",
      "AGENTS.md",
      "README.md",
      "package.json",
      "project.yml",
      "v02.md",
      "v10.md",
      "v2.md"
    ]
  );
}

#[test]
fn copying_a_folder_copies_its_contents_and_refuses_to_enter_itself() {
  let root = tempfile::tempdir().unwrap();
  let source = root.path().join("pages");
  fs::create_dir_all(source.join("nested")).unwrap();
  fs::write(source.join("nested/page.tsx"), "page").unwrap();
  let metadata = fs::symlink_metadata(&source).unwrap();

  let copy = explorer::copy_file(&source, &source, &metadata, true).unwrap();
  assert_eq!(copy, root.path().join("pages copy"));
  assert_eq!(fs::read_to_string(copy.join("nested/page.tsx")).unwrap(), "page");

  assert!(explorer::copy_file(&source, &source.join("nested/pages"), &metadata, false).is_err());
  assert!(!source.join("nested/pages").exists());
}

#[test]
fn a_window_with_added_folders_lists_each_under_its_own_heading() {
  let dir = std::env::temp_dir().join(format!("ws-explorer-roots-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  let (app, lib) = (dir.join("app"), dir.join("lib"));
  fs::create_dir_all(&app).unwrap();
  fs::create_dir_all(&lib).unwrap();
  fs::write(app.join("main.rs"), "").unwrap();
  fs::write(lib.join("lib.rs"), "").unwrap();

  let shown = |folders: &[std::path::PathBuf], closed: &HashSet<std::path::PathBuf>| {
    explorer::window_rows(&app, folders, closed).into_iter().map(|row| (row.name, row.depth, row.root)).collect::<Vec<_>>()
  };
  let entry = |name: &str, depth, root| (name.to_string(), depth, root);
  assert_eq!(shown(&[], &HashSet::new()), [entry("main.rs", 0, false)]);
  let folders = [lib.clone()];
  assert_eq!(shown(&folders, &HashSet::new()), [entry("app", 0, true), entry("main.rs", 1, false), entry("lib", 0, true), entry("lib.rs", 1, false)]);
  // A heading named in the set is closed.
  assert_eq!(shown(&folders, &[lib.clone()].into()), [entry("app", 0, true), entry("main.rs", 1, false), entry("lib", 0, true)]);
  fs::remove_dir_all(dir).unwrap();
}

#[test]
fn folders_with_the_same_name_are_told_apart_by_their_parent() {
  let roots = ["/work/one/api", "/work/two/api", "/work/web"].map(std::path::Path::new);
  assert_eq!(explorer::root_labels(&roots), ["one/api", "two/api", "web"]);
}
