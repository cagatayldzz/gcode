//! Checks that an exported workspace carries no machine-specific data and reads back safely.

use std::path::PathBuf;
use ws_storage::{export_workspace, import_workspace, Category, Project, ProjectList};

fn sample(home: &std::path::Path) -> ProjectList {
  let mut app = Project::new(home.join("code/app"));
  app.name = Some("App".into());
  app.category = Some("work".into());
  app.favorite = true;
  app.favorite_branches = vec!["main".into()];
  app.pinned_branches = vec!["staging".into(), "release".into()];
  app.remote_url = Some("https://octocat:ghp_secret@github.com/octo/app.git".into());
  let mut elsewhere = Project::new(PathBuf::from("/srv/shared"));
  elsewhere.category = Some("gone".into());
  ProjectList {
    projects: vec![app, elsewhere],
    categories: vec![Category { id: "work".into(), name: "Work".into(), collapsed: true }],
    others_collapsed: false,
    active: Some(home.join("code/app")),
  }
}

#[test]
fn an_export_has_no_home_path_no_token_and_no_open_project() {
  let home = PathBuf::from("/Users/someone");
  let text = export_workspace(&sample(&home), &home);
  assert!(!text.contains("someone") && !text.contains("ghp_secret") && !text.contains("octocat:"), "{text}");
  assert!(text.contains("~/code/app") && text.contains("https://github.com/octo/app.git"));
  assert!(!text.contains("active"));
}

#[test]
fn an_import_maps_the_home_folder_and_reports_missing_folders() {
  let sender = PathBuf::from("/Users/someone");
  let text = export_workspace(&sample(&sender), &sender);
  let receiver = tempfile::tempdir().unwrap();
  std::fs::create_dir_all(receiver.path().join("code/app")).unwrap();
  let imported = import_workspace(&text, receiver.path()).unwrap();
  assert_eq!(imported.list.projects[0].path, receiver.path().join("code/app"));
  assert_eq!(imported.list.projects[0].category.as_deref(), Some("work"));
  assert_eq!(imported.list.categories[0].name, "Work");
  assert!(imported.list.projects[0].favorite);
  // The category the file never defined is dropped, and the folder that is not here is reported, not hidden.
  assert_eq!(imported.list.projects[1].category, None);
  assert_eq!(imported.missing, vec![PathBuf::from("/srv/shared")]);
  assert_eq!(imported.list.active, None);
}

#[test]
fn files_that_are_not_workspaces_or_are_from_the_future_are_refused() {
  let home = PathBuf::from("/h");
  assert!(import_workspace("not json", &home).is_err());
  assert!(import_workspace("{}", &home).unwrap_err().contains("format version"));
  assert!(import_workspace(r#"{"format_version":99}"#, &home).unwrap_err().contains("newer"));
}
