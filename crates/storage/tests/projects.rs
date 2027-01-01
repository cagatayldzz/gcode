//! Checks project ordering, categories, active selection, and storage round trips.

use std::path::PathBuf;
use ws_storage::ProjectList;

#[test]
fn adding_a_project_twice_keeps_one_entry_and_activates_it() {
  let mut list = ProjectList::default();
  list.add(PathBuf::from("/work/a"));
  list.add(PathBuf::from("/work/b"));
  list.add(PathBuf::from("/work/a"));
  assert_eq!(list.projects.len(), 2);
  assert_eq!(list.active, Some(PathBuf::from("/work/a")));
}

#[test]
fn removing_the_active_project_activates_the_first_remaining() {
  let mut list = ProjectList::default();
  list.add(PathBuf::from("/work/a"));
  list.add(PathBuf::from("/work/b"));
  list.remove(&PathBuf::from("/work/b"));
  assert_eq!(list.active, Some(PathBuf::from("/work/a")));
}

#[test]
fn the_list_survives_a_save_and_load() {
  let dir = std::env::temp_dir().join(format!("ws-projects-{}", std::process::id()));
  let file = dir.join("projects.json");
  let mut list = ProjectList::default();
  list.add(PathBuf::from("/work/a"));
  list.save(&file).unwrap();
  assert_eq!(ProjectList::load(&file), list);
  assert_eq!(ProjectList::load(&dir.join("missing.json")), ProjectList::default());
  std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn adding_many_skips_listed_projects_and_keeps_the_open_one() {
  let mut list = ProjectList::default();
  list.add(PathBuf::from("/work/a"));
  let added = list.add_all([PathBuf::from("/work/a"), PathBuf::from("/work/b"), PathBuf::from("/work/c")]);
  assert_eq!(added, 2);
  assert_eq!(list.projects.len(), 3);
  assert_eq!(list.active, Some(PathBuf::from("/work/a")));
  let mut empty = ProjectList::default();
  empty.add_all([PathBuf::from("/work/b")]);
  assert_eq!(empty.active, Some(PathBuf::from("/work/b")));
}

#[test]
fn a_project_keeps_its_name_icon_and_color_across_a_save() {
  let dir = std::env::temp_dir().join(format!("ws-appearance-{}", std::process::id()));
  let file = dir.join("projects.json");
  let a = PathBuf::from("/work/atlas");
  let mut list = ProjectList::default();
  list.add(a.clone());
  assert_eq!(list.projects[0].name(), "atlas");

  list.set_appearance(&a, "  Maps  ", Some("rocket"), Some("#4d8dff"));
  assert_eq!(list.projects[0].name(), "Maps");
  list.save(&file).unwrap();
  assert_eq!(ProjectList::load(&file), list);

  // The folder's own name, or nothing, goes back to the default.
  list.set_appearance(&a, "atlas", None, None);
  assert_eq!(list.projects[0], ws_storage::Project { listed: true, ..ws_storage::Project::new(a) });
  std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_list_of_plain_paths_from_an_older_version_still_loads() {
  let dir = std::env::temp_dir().join(format!("ws-legacy-{}", std::process::id()));
  std::fs::create_dir_all(&dir).unwrap();
  let file = dir.join("projects.json");
  std::fs::write(&file, r#"{"projects": ["/work/a", "/work/b"], "active": "/work/b"}"#).unwrap();
  let list = ProjectList::load(&file);
  assert_eq!(list.projects.len(), 2);
  assert!(list.categories.is_empty());
  assert_eq!(list.active, Some(PathBuf::from("/work/b")));
  std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn only_projects_whose_folder_is_gone_are_reported_missing() {
  let dir = std::env::temp_dir().join(format!("ws-missing-{}", std::process::id()));
  let (kept, gone) = (dir.join("kept"), dir.join("gone"));
  std::fs::create_dir_all(&kept).unwrap();
  std::fs::create_dir_all(&gone).unwrap();
  let mut list = ProjectList::default();
  list.add_all([kept.clone(), gone.clone()]);
  assert!(list.missing_paths().is_empty());

  std::fs::remove_dir_all(&gone).unwrap();
  assert_eq!(list.missing_paths(), vec![gone]);
  std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn favorites_append_when_starred_and_keep_their_order_after_saving() {
  let mut list = ProjectList::default();
  for name in ["a", "b", "c"] {
    list.add(PathBuf::from(format!("/work/{name}")));
  }
  assert_eq!(list.favorites().count(), 0, "nothing is starred at first");
  list.set_favorite(&PathBuf::from("/work/c"), true);
  list.set_favorite(&PathBuf::from("/work/a"), true);
  list.set_favorite(&PathBuf::from("/work/c"), true);
  list.set_favorite(&PathBuf::from("/work/missing"), true);
  assert_eq!(list.favorites().map(|project| project.path.clone()).collect::<Vec<_>>(), [PathBuf::from("/work/c"), PathBuf::from("/work/a")]);

  let dir = std::env::temp_dir().join(format!("ws-projects-favorites-{}", std::process::id()));
  std::fs::create_dir_all(&dir).unwrap();
  let file = dir.join("projects.json");
  list.save(&file).unwrap();
  let loaded = ProjectList::load(&file);
  assert!(loaded.favorites().map(|project| &project.path).eq(list.favorites().map(|project| &project.path)));
  list.set_favorite(&PathBuf::from("/work/c"), false);
  assert_eq!(list.favorites().count(), 1);
  list.set_favorite(&PathBuf::from("/work/c"), true);
  assert_eq!(list.favorites().map(|project| project.path.clone()).collect::<Vec<_>>(), [PathBuf::from("/work/a"), PathBuf::from("/work/c")]);
  std::fs::write(&file, r#"{"projects": ["/work/a", {"path": "/work/b"}]}"#).unwrap();
  assert_eq!(ProjectList::load(&file).favorites().count(), 0, "files from before favorites have none");
  std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn starred_branches_belong_to_their_project_and_survive_a_save() {
  let mut list = ProjectList::default();
  list.add(PathBuf::from("/work/a"));
  list.add(PathBuf::from("/work/b"));
  let (a, b) = (PathBuf::from("/work/a"), PathBuf::from("/work/b"));
  list.set_favorite_branch(&a, "develop", true);
  list.set_favorite_branch(&a, "develop", true);
  list.set_favorite_branch(&a, "feature/x", true);
  list.set_favorite_branch(&b, "main", true);
  list.set_favorite_branch(&PathBuf::from("/work/missing"), "main", true);
  assert_eq!(list.favorite_branches(&a), ["develop", "feature/x"], "a branch is starred once");
  assert_eq!(list.favorite_branches(&b), ["main"]);

  let dir = std::env::temp_dir().join(format!("ws-projects-branches-{}", std::process::id()));
  std::fs::create_dir_all(&dir).unwrap();
  let file = dir.join("projects.json");
  list.save(&file).unwrap();
  let mut loaded = ProjectList::load(&file);
  assert_eq!(loaded.favorite_branches(&a), ["develop", "feature/x"]);
  loaded.set_favorite_branch(&a, "develop", false);
  assert_eq!(loaded.favorite_branches(&a), ["feature/x"]);
  std::fs::write(&file, r#"{"projects": ["/work/a", {"path": "/work/b"}]}"#).unwrap();
  assert!(ProjectList::load(&file).favorite_branches(&a).is_empty(), "files from before starred branches have none");
  std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn relocating_a_project_keeps_its_look_and_place() {
  let mut list = ProjectList::default();
  list.add(PathBuf::from("/work/a"));
  list.add(PathBuf::from("/work/b"));
  list.set_appearance(&PathBuf::from("/work/a"), "Alpha", Some("rocket"), Some("#ff0000"));
  list.set_favorite(&PathBuf::from("/work/a"), true);
  list.active = Some(PathBuf::from("/work/a"));
  assert!(list.relocate(&PathBuf::from("/work/a"), &PathBuf::from("/work/c")));
  assert_eq!(list.projects[0].path, PathBuf::from("/work/c"));
  assert_eq!(list.projects[0].name.as_deref(), Some("Alpha"));
  assert!(list.projects[0].favorite);
  assert_eq!(list.active, Some(PathBuf::from("/work/c")));
  assert!(!list.relocate(&PathBuf::from("/work/c"), &PathBuf::from("/work/b")));
  assert!(!list.relocate(&PathBuf::from("/work/missing"), &PathBuf::from("/work/d")));
}

#[test]
fn the_address_a_project_was_cloned_from_is_remembered_and_saved() {
  let dir = std::env::temp_dir().join(format!("ws-remote-{}", std::process::id()));
  std::fs::create_dir_all(&dir).unwrap();
  let file = dir.join("projects.json");
  let mut list = ProjectList::default();
  list.add(PathBuf::from("/work/a"));
  assert!(list.set_remote_url(&PathBuf::from("/work/a"), "git@example.com:o/a.git"));
  // The same address again changes nothing; an empty one never erases what is known; an unlisted project is ignored.
  assert!(!list.set_remote_url(&PathBuf::from("/work/a"), "git@example.com:o/a.git"));
  assert!(!list.set_remote_url(&PathBuf::from("/work/a"), "  "));
  assert!(!list.set_remote_url(&PathBuf::from("/work/none"), "x"));
  list.save(&file).unwrap();
  let loaded = ProjectList::load(&file);
  assert_eq!(loaded.projects[0].remote_url.as_deref(), Some("git@example.com:o/a.git"));
  // It follows the project when the folder is relocated.
  let mut moved = loaded;
  assert!(moved.relocate(&PathBuf::from("/work/a"), &PathBuf::from("/work/b")));
  assert_eq!(moved.projects[0].remote_url.as_deref(), Some("git@example.com:o/a.git"));
  std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn editor_preferences_round_trip_and_older_projects_use_the_defaults() {
  use ws_storage::{LineEndings, ProjectEditorSettings};

  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("projects.json");
  std::fs::write(&path, r#"{"projects":["/old","/custom"]}"#).unwrap();
  let mut projects = ProjectList::load(&path);
  assert_eq!(projects.projects[0].editor, ProjectEditorSettings::default());
  let custom = ProjectEditorSettings { tab_size: 4, hard_tabs: true, line_endings: LineEndings::Crlf, format_on_save: true };
  projects.projects[1].editor = custom;
  projects.save(&path).unwrap();
  let reopened = ProjectList::load(&path);
  assert_eq!(reopened.projects[0].editor, ProjectEditorSettings::default());
  assert_eq!(reopened.projects[1].editor, custom);
  assert_eq!(LineEndings::Preserve.encode("a\r\nb\n"), "a\r\nb\n");
  assert_eq!(LineEndings::Lf.encode("a\r\nb\n"), "a\nb\n");
  assert_eq!(LineEndings::Crlf.encode("a\r\nb\n"), "a\r\nb\r\n");
}

#[test]
fn bookmarked_commits_are_kept_with_their_project() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("projects.json");
  let project = dir.path().join("project");
  let mut list = ws_storage::ProjectList::default();
  list.add_all([project.clone()]);
  list.set_bookmark(&project, "abc", true);
  list.set_bookmark(&project, "def", true);
  list.set_bookmark(&project, "abc", true);
  list.save(&file).unwrap();
  let mut loaded = ws_storage::ProjectList::load(&file);
  assert_eq!(loaded.bookmarks(&project), ["def", "abc"]);
  loaded.set_bookmark(&project, "def", false);
  assert_eq!(loaded.bookmarks(&project), ["abc"]);
}

#[test]
fn nested_and_same_named_roots_are_separate_and_removing_one_leaves_the_others() {
  let mut list = ws_storage::ProjectList::default();
  let (outer, inner, twin) = (PathBuf::from("/work/app"), PathBuf::from("/work/app/vendor/app"), PathBuf::from("/other/app"));
  assert_eq!(list.add_all([outer.clone(), inner.clone(), twin.clone(), inner.clone()]), 3);
  list.set_bookmark(&inner, "abc", true);
  assert!(list.bookmarks(&outer).is_empty(), "a nested root keeps its own settings");
  list.remove(&outer);
  let left: Vec<_> = list.projects.iter().map(|project| project.path.clone()).collect();
  assert_eq!(left, [inner.clone(), twin]);
  assert_eq!(list.active, Some(inner));
}

#[test]
fn added_folders_are_kept_per_project_and_may_not_overlap() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("projects.json");
  let mut list = ProjectList::default();
  let root = PathBuf::from("/work/app");
  list.add(root.clone());
  list.add_folder(&root, "/work/lib".into()).unwrap();
  for overlapping in ["/work/app", "/work/app/src", "/work", "/work/lib/core"] {
    assert!(list.add_folder(&root, overlapping.into()).is_err(), "{overlapping}");
  }
  list.save(&file).unwrap();
  let mut loaded = ProjectList::load(&file);
  assert_eq!(loaded.folders(&root), [PathBuf::from("/work/lib")]);
  loaded.remove_folder(&root, &PathBuf::from("/work/lib"));
  assert!(loaded.folders(&root).is_empty());
}

#[test]
fn pinned_branches_keep_their_order_follow_a_rename_and_are_saved() {
  let folder = tempfile::tempdir().unwrap();
  let file = folder.path().join("projects.json");
  let a = PathBuf::from("/work/a");
  let mut list = ProjectList::default();
  list.projects.push(ws_storage::Project::new(a.clone()));
  list.set_pinned_branch(&a, "staging", true);
  list.set_pinned_branch(&a, "release", true);
  list.set_pinned_branch(&a, "staging", true);
  list.set_favorite_branch(&a, "staging", true);
  list.rename_branch_marks(&a, "staging", "next");
  list.save(&file).unwrap();
  let mut loaded = ProjectList::load(&file);
  assert_eq!(loaded.pinned_branches(&a), ["next", "release"]);
  assert_eq!(loaded.favorite_branches(&a), ["next"]);
  loaded.set_pinned_branch(&a, "next", false);
  assert_eq!(loaded.favorite_branches(&a), ["next"], "unpinning keeps the star");
  loaded.forget_branch_marks(&a, "next");
  loaded.forget_branch_marks(&a, "release");
  assert!(loaded.pinned_branches(&a).is_empty() && loaded.favorite_branches(&a).is_empty());
}
